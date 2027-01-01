# The socket protocol

The daemon's API. The command line, the MCP server and the window are its clients; a desktop
shell or a script integrates Flottille through the command line, which speaks this protocol for
it (`docs/design.md` §3, §11).

## Transport

- One daemon per user listens on the Unix socket `$XDG_RUNTIME_DIR/flottille/daemon.sock`. The
  folder is the user's only (mode 700, owned by the user, checked at every start); a folder open
  to other users is refused. On macOS, where no session sets the variable, it is in the folder the
  system keeps for this user (`/var/folders/…/0/flottille/`, made private as elsewhere). A path longer than a socket may
  have (107 bytes on Linux, 103 on macOS) is refused by every command, in a sentence.
- The socket is a Unix socket on macOS and Windows too (Windows has them since 10 1809), through
  `flottille_system::socket`; the daemon runs on Linux and macOS, not on Windows yet. **Who may connect** is held by the
  rights of files on each: another user of the machine is refused. On Linux and macOS the folder
  (mode 700) and the socket's mode refuse them. On Windows a user may cross a folder they cannot
  read, and the access list the socket takes from its folder refuses them: it names the user, the
  system and the machine's administrators only (`flottille_system::files`). **Who did connect** is
  asked with `socket::peer`: Linux gives the user and the process as they connected
  (`SO_PEERCRED`); macOS the user as they connected, and the last process to use that end
  (`LOCAL_PEERPID`); Windows the process only (`SIO_AF_UNIX_GETPEERPID`), whose user is then read
  from it, so one that is gone, or that may not be asked, counts as another user's.
- The daemon holds an exclusive lock on `$XDG_RUNTIME_DIR/flottille/daemon.lock`, which holds its
  process id, for its whole life. A second daemon finds the lock taken and refuses to start.
- A daemon whose socket is gone, or whose path now leads to another socket (its runtime folder was
  removed), stops itself within a few seconds, as `daemon stop` does (`daemon.stopping`, reason
  `socket`): nobody could reach it.
- The daemon also holds a lock on `$XDG_STATE_HOME/flottille/store.lock` for its whole life. A
  daemon started while another still holds the store (one whose runtime folder was removed, which
  is stopping its agents) waits for it to exit before it opens the store: it never kills, settles
  or resumes the agents of a daemon still alive, and it takes over, as at any start, what that one
  left. Meanwhile `daemon.held-up`, in the runtime folder, holds its pid and the other's: a client
  says so rather than take it for a slow start (`docs/cli.md`).
- The daemon and its agents end with the user's last session, unless `loginctl enable-linger` keeps
  the runtime folder. The socket and the lock carry the sticky bit, so that a cleanup of files
  untouched for 6 hours does not remove them.
- **A client an agent started is refused.** Everything the daemon starts (agents, their
  commands, git, the forges' command lines) descends from it, the daemon is the subreaper of all
  of it (a process orphaned there, even one that detached with `setsid`, is taken in by the
  daemon, not by init), and nothing it starts is a client of its own. So on each connection the
  daemon reads the client's process id (`SO_PEERCRED`) and walks up its parents
  (`/proc/<pid>/stat`): a client that descends from the daemon, or whose ancestry cannot be read
  (gone already, a parent's pid taken since by another process), gets every request answered
  with the error `refused`, "refused: this client was started by an agent; agents act only
  through their tools", for 10 seconds at most, and nothing it sends is done. The daemon's log
  says it once per connection. **What a run left open is still an agent's once the daemon
  restarted**, though it no longer descends from it: each run is given the state folder of its
  daemon (`FLOTTILLE_RUN_OF`), and a client is refused the same way when it, or a process it
  descends from, started with this daemon's (`/proc/<pid>/environ`). That holds for all a run
  opened, a terminal or an editor included, as before the restart: the refusal then says to use a
  terminal the user opened. No process id is kept, and nothing is stopped. The user's own clients (the command line, the window, the pilot
  door an outside agent starts) do not descend from the daemon and are not affected.
- Any command but `flottille daemon` starts the daemon in the background when nobody listens on
  the socket, then talks to it. The daemon started this way writes its output to
  `$XDG_STATE_HOME/flottille/daemon.log`.

- **A request for another machine** of the user's is a line `{"id", "machine", "signed":
  {"device", "nonce", "at", "method", "params"}, "sig"}`, signed by the client with the device
  key (`docs/remote.md`, "Requests from another machine's clients"): the daemon carries it to
  that machine and writes back its answer, under its `id`, then, for `events.watch`, that
  machine's events. A machine that is off is answered `unavailable` (`server is offline since
  22:14`); a request the other machine refuses, `refused`. A client an agent started is refused
  before any of it. The carried request lasts as long as its client's connection: a watch the
  client leaves ends on the other machine too, with no event needed to tell it.

The protocol is written to travel later over an authenticated network transport (design §12):
every request is self-contained, identifiers are opaque strings, and nothing assumes the client
shares the daemon's file system except paths the user typed.

## Framing

Both ways, one JSON object per line (UTF-8, `\n`-terminated, no newline inside an object). A
connection carries any number of requests; answers may come in any order and are matched by id.

### Request (client to daemon)

```json
{"id": "7", "method": "daemon.status", "params": {}}
```

| Field | |
|---|---|
| `id` | A string chosen by the client, opaque to the daemon, unique among its pending requests on the connection. |
| `method` | The method's name. |
| `params` | An object; may be left out when the method takes none. |

### Answer (daemon to client)

```json
{"id": "7", "result": {}}
{"id": "7", "error": {"code": "unknown-method", "message": "unknown method `nope`"}}
```

Exactly one of `result` and `error`. A line that is not a request is answered with an error
without an `id`. An error may carry `data`, what its sentence says as data a client draws, where
its method says so (`service.stop`'s `needed`); a client that does not know it reads the
sentence.

| Error code | |
|---|---|
| `invalid-request` | The line is not a request object. |
| `invalid-params` | The parameters do not fit the method. |
| `unknown-method` | No such method: the catalogue does not name it (["Methods"](#methods)). |
| `unavailable` | The daemon cannot do it now (for example, it is stopping, or its files cannot be written). |
| `refused` | The request is understood and cannot be done; the message is a sentence the user can act on (for example, a folder with no repository). |
| `not-found` | What the request names does not exist (for example, no project of that name). |
| `invalid-config` | A configuration file cannot be used; the message names the file and the key (`docs/projects.md`). |
| `internal` | The daemon failed while answering (a defect of its own): the message names the method, the daemon's log says it, never what was asked. The connection goes on. |

### Event (daemon to client)

```json
{"event": {"seq": 12, "at": 1792843730808, "name": "daemon.started", "data": {}}}
```

Sent only on a connection that subscribed with `events.watch`. The event's fields are in
[`events.md`](events.md).

### What one answer holds

A list or a page a method answers (`agent.show`, `agent.list`, `agent.trees`, `approval.list`,
`bot.list`, `notifications.list`, `workspace.list`, `vault.asks`, `run.list`,
`subscription.list`, `agent.messages`) keeps, of its items, as many as fit with the rest of the answer in 1 MB,
counted whole (one at least), and says `more` when it left some out (`agent.trees`, `agent.messages` and
`agent.show` page on from there; the others give a `cursor`, below): the same for every client, so that an answer read from another
machine fits one frame of the link (1 MiB, `docs/remote.md`). `project.list` is not cut: it holds
the user's own projects, each a settings file of a few kilobytes, so that even hundreds stay far
under it, and a project left out would vanish from every window. A single item past it (one event
of tens of megabytes) is given cut: its long texts end with `‹+N chars›`, its long lists of
sentences with `‹+N more›`, what each leaves out (#2217); an event of a watch or of a ghost that
does not fit the link is sent cut the same way. Another answer past the frame (a list this rule
does not hold, a machine of before) is answered alone `unavailable`, `<method>: its answer is <n>
bytes, more than a link to another machine carries (1048576 bytes)` by the machine that serves it
for another one. A page of the window that reads one opens all the same: a line over its composer
says what was not read, with Try again, and first how many requests wait for the user that it could
not show. The window reads each of these lists
alone: one that fails leaves the rest of that machine as it is, and a toast says what could not be
read.

**The rest of a list** (#2481). `agent.list`, `approval.list` (without `tree`), `bot.list`,
`notifications.list` (without `after`), `workspace.list`, `vault.asks`, `run.list` (without `ended`)
and `subscription.list` that left some out say where: `cursor`, a string that means something to the
daemon alone. The same request with that `cursor` answers what follows, until an answer says
`more: false` and has none. A place in a list never moves while its item is listed, whatever comes,
ends or goes on between two pages: none is given twice, none is missed. The window, the phone and the
command line read these lists whole this way (`flottille_protocol::pages`), on any machine. A daemon
of before gives no `cursor` with its `more` (and refuses the argument as an unknown field): its first
answer is what is shown, and the client says in plain words that some are missing and that it is to be
updated. A `cursor` no answer gave is refused (`invalid-params`). A list one page of which is refused
is said, and never takes the place of the whole one a client knew: the window keeps that one, the
phone adds what it was given to it.

### What the daemon says in a sentence

What the daemon says to the user is a **code and its values**, with the sentence in English beside
(#2678):

```json
{"code": "checks", "pull": "#12", "ended": 3, "of": 4, "says": "Waits for the checks, 3 of 4"}
```

`code` says which sentence it is, a word that never changes; the other fields are its values, each by
its name, a time in milliseconds; `says` is the whole sentence. A client words the codes it knows in the
user's language, from the values, and shows `says` for one it does not know. It never reads a value
out of `says`. `null` when there is nothing to say. A task's `doing` (`bot.tasks`) is the first in this
form; a piece of a project's work (`project.work`) says its own with the same codes.

## Methods

Every method the daemon answers is in the catalogue of `flottille-protocol`
(`crates/flottille-protocol/src/catalogue.rs`), each with its class: `read` for one that changes
nothing (a list, a show, a read, `events.watch`), `drive` for any other (`docs/remote.md`,
"Roles"), and `local` for one answered to the machine's own clients only, never over a link,
whatever the caller's role (`remote.pair`). A method the catalogue does not name is answered `unknown-method` before anything reads
it.

### The classes

Each method beside its class, in the order of this reference. A `viewer` may call the `read`
methods only; a `controller` and a runner's own clients may call every `read` and `drive` method;
no device calls a `local` one over a link (`docs/remote.md`, "Roles").

| Method | Class |
|---|---|
| `daemon.status` | read |
| `daemon.stop` | drive |
| `events.watch` | read |
| `project.list` | read |
| `project.show` | read |
| `project.folders` | drive |
| `project.detect` | drive |
| `project.add` | drive |
| `project.place` | drive |
| `project.create` | drive |
| `project.removal` | read |
| `project.remove` | drive |
| `project.check` | read |
| `project.repositories` | read |
| `project.add_repository` | drive |
| `project.remove_repository` | drive |
| `project.settings` | read |
| `project.programs` | read |
| `project.set_settings` | drive |
| `project.set_conventions` | drive |
| `project.set_message_checks` | drive |
| `project.commit_checks` | read |
| `project.set_commit_checks` | drive |
| `project.ticket` | read |
| `project.progress` | read |
| `project.work` | read |
| `about.show` | read |
| `about.set` | drive |
| `about.reset` | drive |
| `about.share` | drive |
| `settings.shared` | read |
| `settings.check` | read |
| `settings.share` | drive |
| `settings.use_all` | drive |
| `rules.show` | read |
| `rules.set` | drive |
| `rules.reset` | drive |
| `rules.append` | drive |
| `judge.show` | read |
| `judge.set` | drive |
| `judge.reset` | drive |
| `compaction.show` | read |
| `compaction.set` | drive |
| `compaction.set_guidance` | drive |
| `compaction.reset_guidance` | drive |
| `compaction.noticed` | drive |
| `developer.show` | read |
| `developer.set` | drive |
| `developer.reports` | read |
| `developer.report_filed` | drive |
| `developer.reports_export` | drive |
| `developer.timings` | read |
| `developer.report_issues` | read |
| `update.show` | read |
| `update.set` | drive |
| `update.check` | drive |
| `update.download` | drive |
| `update.cancel` | drive |
| `update.restart` | drive |
| `update.hold` | local |
| `update.release` | local |
| `whatsnew.show` | read |
| `whatsnew.seen` | drive |
| `whatsnew.fetch` | drive |
| `extension.list` | read |
| `extension.set` | drive |
| `extension.act` | drive |
| `connection.list` | read |
| `connection.add` | drive |
| `connection.edit` | drive |
| `connection.remove` | drive |
| `connection.review` | drive |
| `connection.accept` | drive |
| `connection.login` | drive |
| `connection.proposed` | read |
| `connection.share_entry` | drive |
| `connection.bind_entry` | drive |
| `connection.share` | drive |
| `connection.browsers` | read |
| `connection.show_browser` | drive |
| `connection.refresh_browser` | read |
| `connection.browser_frame` | read |
| `connection.browser_input` | drive |
| `review.start` | drive |
| `review.stop` | drive |
| `review.list` | read |
| `review.finding` | drive |
| `review.show` | read |
| `review.set` | drive |
| `review.reset` | drive |
| `appearance.show` | read |
| `appearance.set` | drive |
| `tool_results.show` | read |
| `tool_results.set` | drive |
| `sessions.show` | read |
| `sessions.set` | drive |
| `travelled_folder.show` | read |
| `travelled_folder.set` | drive |
| `workspaces_folder.show` | read |
| `workspaces_folder.set` | drive |
| `draft.get` | local |
| `draft.set` | local |
| `draft.clear` | local |
| `draft.list` | local |
| `window.get` | local |
| `window.set` | local |
| `project.hide` | local |
| `project.unhide` | local |
| `project.hidden` | local |
| `vault.list` | read |
| `vault.set` | drive |
| `vault.remove` | drive |
| `vault.merge` | drive |
| `vault.share` | drive |
| `vault.from_file` | drive |
| `vault.asks` | read |
| `vault.ask_dismiss` | drive |
| `vault.ask_accept` | drive |
| `follow.list` | read |
| `follow.show` | read |
| `follow.check` | drive |
| `follow.add` | drive |
| `follow.change` | drive |
| `follow.remove` | drive |
| `follow.read` | drive |
| `follow.allow` | drive |
| `follow.stop` | drive |
| `key.list` | read |
| `key.set` | drive |
| `key.remove` | drive |
| `key.lend` | drive |
| `key.told` | drive |
| `remote.machines` | read |
| `remote.members` | read |
| `remote.launches` | read |
| `remote.sessions` | read |
| `remote.ghost` | read |
| `remote.change` | drive |
| `remote.pair` | local |
| `remote.declare` | local |
| `remote.close` | local |
| `remote.settings` | local |
| `remote.configure` | local |
| `client.presence` | local |
| `tunnel.open` | drive |
| `tunnel.list` | local |
| `tunnel.close` | local |
| `skill.list` | read |
| `skill.show` | read |
| `skill.add` | drive |
| `skill.edit` | drive |
| `skill.remove` | drive |
| `skill.detect` | read |
| `skill.import` | drive |
| `command.list` | read |
| `command.show` | read |
| `command.add` | drive |
| `command.edit` | drive |
| `command.remove` | drive |
| `command.detect` | read |
| `command.import` | drive |
| `task.list` | read |
| `task.show` | read |
| `task.add` | drive |
| `task.copy` | drive |
| `task.edit` | drive |
| `task.remove` | drive |
| `task.run` | drive |
| `setup.list` | read |
| `setup.add` | drive |
| `setup.edit` | drive |
| `setup.remove` | drive |
| `setup.move` | drive |
| `workspace.create` | drive |
| `workspace.list` | read |
| `workspace.show` | read |
| `workspace.step_output` | read |
| `workspace.forge` | read |
| `workspace.ticket` | read |
| `workspace.link_ticket` | drive |
| `workspace.rename_branch` | drive |
| `workspace.prepare` | drive |
| `workspace.remove` | drive |
| `items.list` | read |
| `items.show` | read |
| `items.followed` | read |
| `items.refresh` | drive |
| `run.list` | read |
| `run.output` | read |
| `run.check` | drive |
| `run.start` | drive |
| `run.stop` | drive |
| `run.restart` | drive |
| `run.dismiss` | drive |
| `service.list` | read |
| `service.show` | read |
| `service.add` | drive |
| `service.edit` | drive |
| `service.remove` | drive |
| `service.start` | drive |
| `service.stop` | drive |
| `service.output` | read |
| `agent.start` | drive |
| `agent.run` | drive |
| `agent.send` | drive |
| `agent.upload` | drive |
| `agent.send_now` | drive |
| `agent.unqueue` | drive |
| `agent.answer` | drive |
| `agent.image` | read |
| `agent.file` | read |
| `agent.forget_file` | drive |
| `agent.cancel` | drive |
| `agent.stop` | drive |
| `agent.resume` | drive |
| `agent.quota_resume` | drive |
| `agent.quota_try` | drive |
| `agent.account` | drive |
| `agent.waiting` | read |
| `agent.reload_tools` | drive |
| `agent.compact` | drive |
| `agent.rename` | drive |
| `agent.ending` | read |
| `agent.detach` | drive |
| `agent.mode` | drive |
| `agent.pin` | drive |
| `agent.options` | drive |
| `agent.list` | read |
| `agent.show` | read |
| `agent.read` | read |
| `agent.messages` | read |
| `agent.page` | read |
| `agent.status` | read |
| `agent.tree` | read |
| `agent.trees` | read |
| `bot.create` | drive |
| `bot.list` | read |
| `bot.show` | read |
| `bot.notebook` | read |
| `bot.tasks` | read |
| `bot.sessions` | read |
| `bot.coming` | read |
| `bot.past` | read |
| `bot.listens` | read |
| `bot.listen_pause` | drive |
| `bot.listen_resume` | drive |
| `bot.listen_remove` | drive |
| `bot.set` | drive |
| `bot.suggest_models` | read |
| `bot.starts` | read |
| `bot.set_starts` | drive |
| `bot.send` | drive |
| `bot.remove` | drive |
| `bot.hide` | local |
| `bot.unhide` | local |
| `bot.hidden` | local |
| `approval.list` | read |
| `approval.show` | read |
| `approval.approve` | drive |
| `approval.deny` | drive |
| `subscription.list` | read |
| `subscription.cancel` | drive |
| `wake.add` | drive |
| `wake.change` | drive |
| `wake.remove` | drive |
| `subscription.resume` | drive |
| `leave.list` | read |
| `leave.withdraw` | drive |
| `exception.list` | read |
| `exception.withdraw` | drive |
| `inbox.list` | read |
| `notifications.list` | read |
| `notifications.read` | drive |
| `notifications.status` | read |
| `notifications.settings` | read |
| `notifications.set_settings` | drive |
| `notifications.unshown` | local |
| `presence.set` | local |
| `routine.list` | read |
| `routine.show` | read |
| `routine.add` | drive |
| `routine.edit` | drive |
| `routine.run` | drive |
| `routine.pause` | drive |
| `routine.resume` | drive |
| `routine.remove` | drive |
| `routine.open` | drive |
| `usage.stats` | read |
| `done.show` | read |
| `memory.list` | read |
| `memory.show` | read |
| `memory.settings` | read |
| `memory.set` | drive |
| `memory.notes` | read |
| `memory.file_now` | drive |
| `memory.write` | drive |
| `memory.edit` | drive |
| `memory.move` | drive |
| `memory.remove` | drive |
| `memory.pin` | drive |
| `memory.types` | read |
| `memory.type_set` | drive |
| `memory.type_retire` | drive |
| `provider.list` | read |
| `provider.enable` | drive |
| `provider.disable` | drive |
| `provider.check` | drive |
| `provider.set_judge` | drive |
| `provider.set_new_session` | drive |
| `provider.set_new_session_mode` | drive |
| `provider.set_new_session_title_rule` | drive |
| `provider.judge_noticed` | drive |
| `provider.add_account` | drive |
| `provider.remove_account` | drive |
| `provider.set_account` | drive |
| `provider.rename_account` | drive |
| `signin.list` | read |
| `signin.start` | drive |
| `signin.code` | drive |
| `signin.cancel` | drive |
| `signin.sign_out` | drive |

### `daemon.status`

No parameters. The result:

```json
{
  "version": "0.1.0 (local, dd939a5ec692)",
  "protocol": 2,
  "pid": 4242,
  "uptime_s": 192,
  "agents": {"running": 0, "waiting_for_user": 0, "failed": 0},
  "sandbox": {
    "landlock_abi": 6,
    "private_mounts": true,
    "browser_network": true,
    "ssh_lent": true,
    "warnings": []
  },
  "github": {
    "hour": {"asked": 61, "unchanged": 54, "by": {"workspaces": {"asked": 61, "unchanged": 54}}},
    "day": {"asked": 940, "unchanged": 802, "by": {"workspaces": {"asked": 700, "unchanged": 640}, "tools": {"asked": 240, "unchanged": 162}}},
    "left": 0.93,
    "limited_until": null,
    "limit": null
  }
}
```

`version` is the full version: the release and, for a build from a git checkout, its commit.
`protocol` is the version of the protocol, raised by any change of a method, an answer or an event
that an older client would misread (`docs/remote.md`, "The version").
`agents` counts the agents running (starting or in a turn), the root agents waiting for the user
(with a request the user holds, `approval.list`, or a question not answered yet), and the agents
that failed (`docs/agents.md`).
`github` is what the daemon asked of GitHub since it started (`docs/forges.md`, "GitHub's limit"):
its calls in this hour of the clock and in the last day, those answered "not modified", which
GitHub does not count, and by whom; the smallest share left of its limits when it was read
(`null` otherwise), and, while reads wait for the limit, reached or only near (under a twentieth left,
once a read waits), the reset they wait for (`limited_until`, ms) and the sentence that says which
(`limit`: `GitHub's limit is reached until 22:40`, `GitHub's limit is nearly reached: some reads wait
until 22:40`); both `null` otherwise.
`sandbox` is what confines the daemon's commands (`docs/vault.md`, "The runtime folder"):
Landlock's ABI (0 without it), whether they start in their private mount namespace, whether the
user's SSH agent is lent to a push the gate lets through (`ssh_lent`: false when what its `ssh`
reads could be written by a confined command, the reason then among the warnings), whether an
agent-browser connection's browser can run in a network of its own (`browser_network`,
`docs/vault.md`, "The browser's network"), and a sentence
for each gap, which `flottille doctor` adds to its warnings. On macOS, whose sandbox is another, its
ABI is 0 and each of the others false; the sentences say what that sandbox leaves open and what is
refused still or, when it failed its check at the daemon's start, why everything is
(`docs/vault.md`, "The sandbox of macOS").

### `daemon.stop`

No parameters. The result is `{"stopping": true, "compacting": <bool>}`, `compacting` when bots,
picked now, compact before it goes (`docs/bots.md`, "Its compaction": 90 seconds in all); the
daemon then removes its socket, stops everything but those bots, emits `daemon.stopping`, lets them
compact, lets the subscribers receive what remains, closes every connection and exits.

### `events.watch`

Subscribes the connection to the event stream.

| Parameter | |
|---|---|
| `after` | Optional event number. With it, the stored events numbered after it are sent first, oldest first, then the new ones. Without it, only the events emitted after the subscription. |
| `client` | Optional: what the client is. `window` makes the daemon read the items at the window's rhythm for as long as this connection is open ([`items.md`](items.md), "Rhythm"). |
| `forge` | Optional: `[project, workspace]`, watched for its forge as `workspace.forge {watch: true}` does, for as long as the subscription lasts. It is how a watch of another machine keeps a forge read: that machine serves each request of its own on a connection that ends with its answer, and a subscription's connection is the one that lasts. |

The result is `{"after": <n>}`, the number the stream starts after. It is written before the
first event. Then every event follows, in the order of its number, none missing and none twice,
until the connection closes. A client that lost its connection resumes with the `seq` of the last
event it saw as `after`.

A client that reads nothing of what it is written for 20 s has its connection closed, whatever it
asked; the others are not held ([`reference/daemon.md`](reference/daemon.md), "A client that stops
reading").

A subscription that ends while its client stays (its events could not be read) ends its
connection: a client never waits on a watch that sends nothing more, it watches again after its
last event. So does one carried to this machine by its own name. A stored event that cannot be
read is passed, said by its number in the daemon's log, and a client passes a line of an event it
cannot read in the same way: one bad event never stops a stream nor fails its page.

### The project methods

A project is a folder registered with its configuration (`docs/projects.md`). A project in a
result is the object of its file with every default filled in:

```json
{
  "name": "app",
  "folder": "/work/app",
  "branch_prefix": "app",
  "workspaces_root": "$XDG_DATA_HOME/flottille/workspaces/app",
  "default_repositories": "all",
  "max_children": 12,
  "run_time_limit": 1800,
  "never": [],
  "repositories": [{"path": ".", "remote": "origin", "base": ["main"], "depends_on": []}]
}
```

`workspaces_root` is an absolute path in a real answer: `$XDG_DATA_HOME` stands for the user's data
folder here. It is where the project's workspaces are made now (`docs/projects.md`, "Where the
workspaces go"); `workspaces_root_own` is added, as the file says it (`~` and `<project>` not yet
filled in), when the project names a folder of its own. `default_repositories` is `"all"` or a list of repository paths; `variables` and
`commands` are left out when empty. The files are the user's to edit: before it answers any `project.*` request, the
daemon reads them again and announces what changed in them since the last such request as events
(`docs/events.md`).

Parameters that do not fit a method are answered `invalid-params`.

#### `project.list`

No parameters. The result is `{"projects": [...], "errors": [...]}`: the projects by name, and the
files that cannot be used, each `{"name", "file", "message"}` (`file` is `projects/<name>.toml`, the
message starts with the key at fault). A file with an error does not hide the other projects.
It also holds `unconfigured`: the projects with no file at all that the store still holds live
sessions or workspaces of, each `{"name", "sessions", "workspaces"}` (the sessions are every agent
not ended, a child whose root ended included). `project.remove` removes them as any project ("Removing a project", `docs/projects.md`).

#### `project.show`

`{"name"}`. The result is the project, each repository with `branch`: the branch its checkout in
the project folder is on now, `null` when it is on none (a detached checkout, a folder git cannot
read, or one that is not a repository of its own yet). `project.list` leaves it out: it runs no git.
When the project follows a default that cannot be followed (`workspaces.toml` is invalid, see
`workspaces_folder.show`), the result also holds `workspaces_default_error`, the reason; the data
folder is what `workspaces_root` then is. `not-found` when there is none,
`invalid-config` when its file cannot be used.

#### `project.folders`

`{"path"?}`. The folders inside `path` (absolute, or `~` or starting with `~/`; the home of the
user the daemon runs for, `HOME`, when left out), for a client that picks where a project is added
rather than typing it (`docs/remote.md`, "Paths are picked, not typed"): `{"path", "shown",
"parent", "folders": [{"name", "path", "repository", "repositories", "project"}]}`. `shown` is the path from `~`
(`~/code`); `parent` is `null` at `/`. The folders are in alphabetical order, hidden folders and
links left out; `repository` says whether the folder is a Git repository itself, `repositories` how many `project.detect` would find in each, and `project` the
name of the project already registered there, `null` when none. `refused` when the path is not
absolute or cannot be read. It is `drive`: only what adds a project needs it.

#### `project.detect`

`{"folder", "name"?}`. What `project.add` would register, written nowhere: `{"name", "folder",
"shown", "repositories", "base", "branches", "forges", "start"}`. `shown` is the folder from `~`, `base` is the main branch of each repository, by path, as it is
read (`docs/projects.md`, "Adding a project"). `start` is `null`, or for a folder that holds no
repository `{"author", "left_out"}`: one would be started there, its first commit signed by `author`
(`Ada <ada@example.org>`), `null` when Git has no name, without what `left_out` names. `branches`
are those of each repository, its main one first, and `forges` the forge its remote's address names,
declared nowhere yet. `folder` is absolute, or `~` or starting with `~/` (the home of the user the
daemon runs for, `HOME`), as the client's user typed it; the result's `folder` is its resolved
form (the `~` expanded, links followed), the one the project file holds. `~other` is not
expanded. `name` is a slug of the folder's name when left out, numbered when a project has it (`app-2`). The repositories are the folder
itself (`.`) if it holds a `.git` (a folder or a file), then the folders one or two levels down
that do, alphabetically; hidden folders and links are not looked into.

`refused` when the folder is not absolute (once a `~` is expanded), does not exist or is not a
folder; when no name can be made from it or the one given is not a name; when it holds no
repository and none can be started there (it holds the home, it is part of a repository, it cannot
be written); when a project already has that name or that folder.

#### `project.add`

The same parameters and the same refusals as `project.detect`, and `repositories`: the list the
user confirmed, as `project.detect` gave it. When it is there and the daemon's own detection now
differs, the request is `refused` with a sentence saying the repositories changed since they were
shown and to run it again; nothing is written. A client that shows no list leaves it out.

Registers the folder: writes `projects/<name>.toml` with the repositories detected, each with the
remote `origin` and its main branch for base, and answers the project. Nothing is written in the
folder or its repositories.

`base` (`{"<path>": "<branch>"}`) is the branch the work starts from where it is not the main one,
`forges: true` declares the forges `project.detect` read, and `issues` is the path of the repository
whose GitHub issues are the project's tickets. A branch that is not there, or issues of a repository
that is not on GitHub, is `refused`.

A folder that holds no repository is `refused`, unless `start` is `true`: the user was told, and
accepts, that one is started there, with a first commit of what it holds. `author`
(`{"name", "email"}`) signs it when Git has no name, and is written in that repository's settings
alone; without it, a Git with no name is `refused`, nothing written.

#### `project.place`

`{"name", "in"?}`. Where `project.create` would make a project from nothing, made nowhere:
`{"name", "folder", "shown", "places": [{"path", "shown", "beside"}], "author"}`. `name` is the slug
of the one given, `folder` its folder, `shown` that folder from `~`. `in` is the folder it goes in,
absolute or from `~`: the first of `places` when left out. `places` are those offered: beside the
user's other projects when there are some (`beside`), then `~/Flottille`. `author` is as in
`project.detect`'s `start`. `refused` when no name can be made from the one given, when a project
or a folder there has it, when there is no folder `in` (but `~/Flottille`, made the first time) or
when it cannot be written.

#### `project.create`

The same parameters and refusals as `project.place`, and `author` as in `project.add`. Makes the
folder, its repository and an empty first commit, registers it and answers the project. What it
made is taken back when it fails on the way.

#### `project.removal`

`{"name"}`. What removing the project would do, changing nothing (`docs/projects.md`, "Removing a
project"): `{"name", "sessions": [{"id", "title", "parent"}], "runs": [{"run", "name", "line",
"agent"}], "workspaces": [{"name", "branch", "state", "losses", "digest"}]}`. `sessions` are its roots not
ended, `runs` its command runs still running, `workspaces` by name, each `state` `clean`,
`uncommitted` (files not committed, whatever else), `unpushed` (only commits on no remote) or
`unknown` (its state could not be read, `losses` saying why), `losses` the sentences
`workspace.remove` would refuse with, `digest` an opaque string for the state its worktrees were
read in (each one's commit, `git status` and the content of each file that names), empty when it
could not be read. A workspace whose removal waits for a disk that is not mounted has `left`, the folder
its files stay in: it is forgotten without its disk. `not-found` when there is no such project.

#### `project.remove`

`{"name", "discard"?: [{"name", "losses", "digest"}]}`. Stops the project's agents (roots and children) and
waits for their processes, stops its command runs, removes its workspaces that would lose
nothing, then removes the project's file (`docs/projects.md`, "Removing a project"). `discard` is
what the user was shown and agreed to lose: the workspaces of `project.removal`, each with its
`losses` and its `digest` as given there (`digest` is required). A workspace that would lose work
is removed too only when it is listed, each of its losses now is among those listed and its digest
now is the one listed, read again right before its forced removal; otherwise it is kept, with
`"changed": true`. A file not committed is one loss whatever it holds: the digest is what tells
that more was written in it since.
The result says what was done:

```json
{"removed": "shop",
 "stopped": {"agents": [{"id", "title", "parent"}], "runs": [{"run", "name", "line", "agent"}]},
 "workspaces": {"removed": [{"name", "branch", "branches"}], "kept": [{"name", "why": ["…"], "changed"?: true}]}}
```

A project whose file was gone when the removal began has no file to remove, and one that came
back during the wait (put back by hand, or by `project.add`) is kept with its file: the result is
then `{"removed": null, "project_kept": "…", "stopped", "workspaces"}`, what was asked of the agents,
runs and workspaces done.

`branches`, and `left` for one forgotten without its disk, as `workspace.remove` gives them. The folder and its repositories' checkouts are never
touched. Meanwhile nothing starts in the project: `agent.run`, `agent.start`, `agent.resume`,
`workspace.create`, `task.run` and every edit of the project's file are `refused`, "project
<name> is being removed". `not-found`
when there is no such project; `refused` when it is being removed already, or when a step failed
partway, the project still known and the sentence saying what failed and what was done.

#### `project.check`

`{"name"}`. Detects the folder's repositories again and says how they differ from the configuration,
changing nothing: `{"name", "folder", "new", "missing"}`, `new` the repositories detected and not
configured, `missing` the ones configured and no longer there. `refused` when the folder no longer
exists.

#### `project.repositories`

`{"name"}`. The project's repositories as their checkouts stand, for its page in the window:
`{"name", "folder", "repositories": [{"path", "found", "branch", "remote", "url", "forge", "base",
"branches"}], "new"}`. `found` is false when the folder no longer holds the repository; `branch` is
the branch its checkout is on (`null` when on none); `url` the remote's address, credentials taken
out and masked, `null` when it has no such remote: the window says "local only"; `forge` the one
declared; `base` its base rule; `branches` its local branches. `new` lists the repositories the
folder holds that the file does not name, detected again as `project.detect` detects them.

#### `project.add_repository`

`{"name", "path"}`. Writes a `[[repositories]]` with that `path` (relative to the folder, `.` for
the folder itself) in the project's file, where it stands, what is around it kept, the other keys
left to their defaults (`origin`, base `["main"]`), and answers as `project.repositories`.
`refused`, with nothing written, when the path leads out of the folder, holds no `.git`, or is
already one of the project's.

#### `project.remove_repository`

`{"name", "path"}`. Removes that repository's `[[repositories]]` from the file, its comments
going with it and everything else kept, and answers as `project.repositories`. The project only
forgets it: its folder, its branches and the worktrees of the workspaces that took it are never
touched. `refused`, with nothing written, when it is not one of the project's, is the last one,
or the file would no longer be one the daemon can use (another repository depends on it, a task
or a setup step runs in it…), with the key at fault.

#### `project.settings`

`{"name"}`. The project's forges and tracker as its Settings show them (`docs/forges.md`, "The
forge of a repository"): `{"name", "folder", "repositories": [{"path", "remote", "depends_on",
"url", "forge", "proposal", "disagrees"}], "tracker", "obsolete", "pushes_unlifted", "pushes_unlent"}`. `depends_on` lists the paths
of the repositories it depends on (`[]` when none), `url` is the remote's address (credentials taken
out, masked; `null` when it has none), `forge` the one declared (`null` when none), `proposal` what
the address proposes (`null` when nothing), `disagrees` why the declared forge is not where the
remote leads (`null` when it is). `obsolete` lists the keys of the file that are no longer read
(the old `[forges]`, `[agent_actions]`, a command's former `grants` and `children`), each with what
replaces it. `pushes_unlifted` says why no push an agent asks for is run outside the sandbox, so
that every such push is refused (no Landlock, no `git` only root may change: `docs/vault.md`, "The
runtime folder"); `null` when pushes are run. `pushes_unlent` says why the user's SSH agent is lent
to no push, so that a push over SSH is refused, as `flottille doctor` says it; `null` when it is
lent. Nothing is asked of a forge.

#### `project.programs`

`{"name"}`. The command lines the project's forges and tracker need, checked (`docs/forges.md`,
"The programs it needs"): `{"repositories": [state…], "tracker": state | null}`, one state for each
repository that declares a forge (with its `repository`, that repository's path in the project),
and the tracker's when the project declares one. A program is asked once for a host
(and, for `bkt`, a workspace or project) however many repositories use it, all together. A state is:

```json
{"program": "gh", "host": "github.com", "found": true, "path": "/usr/bin/gh", "version": "2.60.0",
 "signed_in": false, "signed_in_to": null, "install": null,
 "sign_in": {"commands": ["gh auth login"]}, "problem": null}
```

`program` is `gh`, `bkt` or `acli`; `host` is GitHub's, the Bitbucket server's or the Jira site;
`path` is where the program is (`null` when it is not found), never the repository's.
`signed_in` is `null` when the program is not found or could not say (`problem` then says why,
masked); `signed_in_to` is the other site `acli` is signed in to when it is not the tracker's
(`signed_in` is then `false` and `sign_in` the switch command). `install` is there when the program is not found: `{"page", "command"}`, the program's
installation page and a command (`null` where none fits most systems); `sign_in` is there when it
is found and signed out: `{"commands": [...]}`, in order. A program is run for `--version` and for
its sign-in check only, never for anything else. Of what `gh auth status` prints a signed-in `gh`
state also holds `account` (its login masked to the first letter, `o***`), `scopes` (the names of
its token's scopes, `null` when the token lists none) and, per repository, `missing_scopes` (the
scopes a push of that repository needs that `scopes` lacks: `repo`, and `workflow` when the
repository has `.github/workflows/` and is pushed over HTTPS; empty when `scopes` is `null`) and `scope_warning` (the one
line that says whose `gh` it is and what to run, `null` when nothing is missing; `docs/forges.md`,
"Which `gh`, which scopes"). Nothing else it prints of the account is kept, and never a token.

#### `project.set_settings`

`{"name", "repositories": [{"path", "forge", "base", "depends_on"}], "tracker", "branch_prefix"?, "windows"?}`. Writes each listed
repository's `forge` (removed when `null`; a repository left out is unchanged), its `base` (the base
branches in order of preference, one at least) and its `depends_on` (the paths of the repositories it
depends on, `[]` for none) when they are given, and the project's `[tracker]` (removed when `null`
or left out) in its file, where they stand, what is around them kept, and answers as
`project.settings` (which also gives the project's `branch_prefix`). `branch_prefix` is written when
given, `""` included (no prefix: the branch of a workspace is its name), and kept when left out;
a space in it is refused (`invalid-config`). `windows` (`true` or `false`) is whether the
project's runs may open windows on the user's screen (`docs/tools.md`): `true` writes `windows =
true`, `false` removes the key, left out keeps it; `project.settings` gives it. No tool of an agent
gives it. A `base` or a `depends_on` left out keeps the file's: a client that knows only
the forge is not affected. A change of base is used by the workspaces created after it; the ones
already made keep theirs. `refused`, with nothing written, when a path is not one of the project's,
a forge or the tracker cannot be used (naming its key), a forge is not where its repository's
remote leads (`api cannot be declared on GitHub acme/api: its remote origin: it leads to
github.com/other/api, not to GitHub acme/api; nothing was saved`), a base branch is not on the
remote (`web: trunk is not a branch of the remote origin; nothing was saved`, read with `git
ls-remote`; from the tracking refs last fetched when the remote cannot be read, from the repository's
own branches when it has no such remote), or a dependency is on the repository itself, on one the
project lacks or closes a cycle (`projects/app.toml: repositories[0].depends_on: cycle web -> api
-> web; nothing was saved`).

#### `project.set_conventions`

`{"name", "branch_format"?, "pull_request_template"?, "title_rule"?}`. Writes the project's branch
format (the top-level `branch_format`), pull request template (`[pull_requests]`'s `template`) and
title rule (the top-level `title_rule`) in its file, where they stand (`docs/projects.md`, "Branch
format", "Pull request template", "The title rule"): each is kept when left out and removed when
empty (a template of blanks is empty). Answers `{"name", "branch_format", "pull_request_template",
"title_rule"}`, `null` for one that is off; `project.settings` gives them too. `refused`, nothing
written, when the branch format is not a regular expression, with the reason (`the branch format
^(feat is not a regular expression (unclosed group); nothing was saved`), or the title rule is on
several lines or longer than 500 characters. It is the user's alone: no tool of an agent writes
them.

#### `project.set_message_checks`

`{"name", "checks"}`. Writes the project's message checks (`docs/projects.md`, "Message checks"),
every one in order, in its file where they stand: `message_checks`, removed when `checks` is empty
(a blank line is left out). Answers `{"name", "message_checks"}`. `refused`, nothing written, when a
line cannot be split without a shell or does not name `{message}` (`the check `lint x` cannot be
used: must name {message}, the file that holds the message it checks; nothing was saved`). It is the
user's alone: no tool of an agent writes the checks, which Flottille runs outside the gate.

#### `project.commit_checks`

`{"name"}`. Each repository's commit checks (`docs/projects.md`, "Commit checks") and what its
hooks in the project's folder propose: `{"name", "repositories": [{"path", "pre_commit",
"commit_msg", "proposed": [{"hook", "line", "from"}], "left_out": [{"hook", "line", "from",
"why"}]}]}`, in the file's order. `hook` is `pre-commit` or `commit-msg`, `from` the file it was
read from, relative to the repository; a line already saved for its hook is not proposed again, and
`left_out` holds the commands of a hook file that cannot be a check, with why (shell syntax). The
hooks are read, never run, and every line is masked.

#### `project.set_commit_checks`

`{"name", "repository", "pre_commit"?, "commit_msg"?}`. Replaces one repository's commit checks,
every one in order, in its file where it stands: `commit_checks = { pre_commit = […], commit_msg =
[…] }` of its `[[repositories]]`, removed when both are empty (a blank line is left out). Answers
what `project.commit_checks` does. `refused`, nothing written, when the project has no such
repository, or a line cannot be split without a shell (with the sentence a `run` line gets for its
shell syntax), a `commit-msg` one does not name `{message_file}` or a `pre-commit` one does (`the
commit-msg check `lint x` cannot be used: must name {message_file}, the file that holds the
commit's message; nothing was saved`, its hook named). It is the user's alone: no tool of an
agent writes them.

#### `project.ticket`

`{"project", "ticket"}`. Reads a ticket of the project's tracker before any workspace has it, for
the new-workspace form's preview (`docs/tickets.md`): `{"project", "ticket", "tracker",
"tracker_said", "problem"}` and, once read, the fields of `workspace.ticket`. `problem` says why it
is not taken or not read; it is not a refusal.


#### `project.progress`

`{"project"}`. The milestones of the project's tracker and their tickets, for the window's
Progress tab of a project's page (`docs/tickets.md`, "Progress"): `{"project", "tracker" (github or jira),
"milestones", "problem"}`. Each milestone is `{"id", "name", "source", "jira_project", "state"
(open or closed), "due", "closed_at" (the day GitHub closed it, when it says so), "url", "read",
"problem" (why a Jira version's tickets could not be read), "counts": {"done", "review", "progress", "todo", "other",
"total"}, "groups"}`, each group `{"name", "category" (new, indeterminate, review, done or
other), "tickets"}`, each ticket `{"key", "title", "state", "status", "url", "workspaces",
"pulls"}`, each pull request `{"repository", "key", "title", "state", "ci", "url"}`. `read` is
false for a released Jira version, whose tickets are not read, or whose search failed (its own
`problem` says why). The top-level `problem` says why the milestones
could not be read (`milestones` is then empty); it is not a refusal. `refused` for a project that
declares no tracker.

#### `project.work`

`{"project"}`. The project's work, each ticket with its sessions and its pull requests as one piece
(`docs/projects.md`, "Its work"), from the store: nothing is read of a forge or of a tracker.

```json
{"project": "app",
 "counts": {"waiting_for_you": 0, "in_progress": 1, "to_do": 12, "done": 3},
 "bots": [{"id": "3f9a1c2b7d04", "name": "Ada", "machine": null, "open": 1}],
 "more": false,
 "pieces": [{"id": "ticket #5", "title": "The login fails", "state": "in_progress",
   "doing": {"code": "checks", "pull": "#12", "ended": 3, "of": 4,
     "says": "Waits for the checks, 3 of 4"},
   "asks": null,
   "tickets": [{"key": "#5", "title": "The login fails", "state": "open", "status": null,
     "url": "https://github.com/acme/api/issues/5", "mine": true}],
   "pulls": [{"repository": "api", "key": "#12", "title": "Add the login page", "state": "open",
     "url": "https://github.com/acme/api/pull/12", "author": "maya", "mine": false,
     "checks": {"ended": 3, "of": 4, "failing": 0}}],
   "sessions": [{"id": "3f9a1c2b7d04", "title": "Fix the login", "state": "idle",
     "needs_you": false, "machine": null, "bot": null, "workspace": "login"}],
   "tasks": [], "workspaces": ["login"]}]}
```

- `pieces` are in order: `waiting_for_you`, `in_progress`, `to_do`, then `done`, those done in the
  last seven days, the last first. `counts` is how many there are of each, those left out of
  `pieces` counted (`more`, "What one answer holds": the last ones are left out).
- `state` is one of a task's words. `doing` says it in a sentence ("What the daemon says in a
  sentence"), never `null`: with the codes and the values of a task's `doing` (`you`, `someone`,
  `session`, `checks`, `review`) when one is sure, else `{"code": "in_progress"}`, `{"code":
  "to_do"}` or `{"code": "done", "at"}`, `at` when it was, in milliseconds.
- `id` names the piece among the project's, a string that means nothing else: it stays while the piece
  has the same ticket, else the same pull request, task or session.
- `asks` is who asks the user something for it, a session of it, else the bot whose task waits:
  `{"agent", "machine", "text"}`, `agent` the session or the bot whose card answers it, `machine` the
  name of its machine when it is another, and `text` the first line of its first question, else what
  the first request held for the user does (the `title` of its `deed`), `null` for what another machine
  asks. `null` when nobody asks anything, even
  in a piece that waits for the user: its bot only said so.
- `bots` are those that work on the project: each bot of this machine that covers it, and any bot one
  of its pieces is in the hands of (a task of its, a session it leads), on whatever machine. `open` is
  how many of these are not done; those with some come first.
- A ticket no round read yet has `null` for all but its `key`. A pull request with no check has
  `checks` `null`. A session is a live one, `state` as `bot.tasks` says it, `machine` the name of
  another machine it runs on, `workspace` the one it works in on this machine, `null` for the project
  folder, and `bot` the id of the bot that leads it. `tasks` are the bots' tasks
  of the piece (`{"id", "bot", "title", "state"}`), `workspaces` those linked to its tickets.

`project.work_changed` (`docs/events.md`) says when to read it again.

### The rules methods

`rules.show`, `rules.set` and `rules.reset` read, write and reset how agents are told to work
(`docs/projects.md`, "Rules"). Each takes an optional `project`: without it they act on the user's
rules for all projects (`rules.md` in Flottille's configuration folder), with it on the project's
own (the `rules` key of its file, where it stands, what is around it kept).

- `rules.show {project?}` answers `{"project", "text", "source", "cut", "default", "global"}`: the
  text agents created from now on get at that level, its `source` (`default`, `global` or
  `project`), why it was cut to the limit (`null` when it was not), Flottille's default text, and
  the text a project without its own follows.
- `rules.set {project?, text}` writes the text and answers as `rules.show`. `refused` above
  8,000 characters. An empty text is no rules.
- `rules.reset {project?}` removes the file or the key, and answers as `rules.show`.
- `bots: true`, in place of `project`, on each of the three is the text of the bots, `bot-rules.md`
  (`docs/bots.md`, "Its instructions"): `source` is `bots` once the user wrote one, else that of
  the text of every project, which the bots follow until then.
- `rules.append {project?, text}` adds `text` to what was **added** to the rules (the memory's
  **Copy to my rules**): with `project`, to the project's `rules_added` key; without, to
  `rules-added.md` beside `rules.md`. It is written at once, while held, after what was added
  before, a blank line between, and answers as `rules.show`. It never copies the rules that apply
  into a file: the added part follows them, whatever they are (the user's, all machines', the
  default). `rules.show` says it as `added`; `rules.set {project?, added}` edits it, an empty text
  removing it.

A change to the user's rules emits `rules.changed {project: null}`; a project's emits
`project.changed` like any edit of its file.

### The about methods

`about.show`, `about.set` and `about.reset` read, write and forget what the user says of themselves,
which every agent reads (`docs/design.md` §8, "Instructions"): `about.toml` in Flottille's
configuration folder, with the keys `name` (what agents call the user), `pronouns` (how to refer to
them, one line) and `notes` (anything every agent should know). Each is optional.

- `about.show {}` answers `{"name", "pronouns", "notes", "own", "all", "limit", "cut"}`: the three
  texts agents read (`""` for one said nowhere), the fields this machine holds itself (`own`, their
  keys: written in `about.toml`), the values of all machines (`all`, `{"name", "pronouns",
  "notes"}`, `null` while this machine has no hub: `docs/remote.md`, "Settings for all machines"),
  the notes' limit (8,000 characters) and why a text past a limit is cut for the agents (`null`
  when none is). A field this machine holds is what agents read; one it does not hold is all
  machines' value. `invalid-config` for a file that is not TOML.
- `about.set {name?, pronouns?, notes?}` writes the fields given as this machine's own, keeps the
  others, clears one given empty (with a hub, it then follows all machines' value again), and
  answers as `about.show`. `refused` above 8,000 characters for the notes, above 100 for
  a name or `pronouns`, and for a name or `pronouns` on more than one line. What the user wrote
  around the keys by hand is kept.
- `about.reset {}` removes the file, and answers as `about.show`: with a hub, every field follows
  all machines again.
- `about.share {name?, pronouns?, notes?}` sets the values of all machines, the fields given, as
  `about.set` checks them; one given empty is cleared for all machines. Only as a request signed
  by the user's device (`docs/remote.md`, "Requests from another machine's clients"), by a member
  that is no viewer, on a machine that has a hub; else `refused`. The daemon keeps it, seals it for
  every machine and gives it to the hub, at once or at its next session to it; `refused` when a
  value, sealed, would be larger than the hub keeps. Answers as `about.show`, with `hub`: `sent`
  (to the hub open now, before it answers: its refusal emits `settings.share_refused`), `later`
  (the hub out of reach: given at the next session) or `old-hub` (a hub of before the values of
  all machines, which keeps none).

A change emits `about.changed {}`, and so does a value of all machines this machine takes from the
hub. An agent reads About you with `project {action: about}` and proposes a change of this
machine's with `set_about`, which goes through `about.set` once the user allows it, in every mode
(`docs/tools.md`, "The project"). With `all: true` it proposes the values of all machines: the
window's Allow signs `about.share` with the card's fields on the device, then approves the request,
whose call is answered `not executed` unless the values of all machines then carry them; the share
stands even when that approval fails. No tool
of an agent calls `about.share` or `about.reset`.

### The settings of all machines

The settings a machine often overrides (`docs/remote.md`, "Settings for all machines"), each a
value of all machines under its name, a text: `new_session` (`{"provider", "model"?, "effort"?}` in
JSON), `judge` and `compactor` (`"none"`, or `{"provider", "model"?}` in JSON, with `effort` for
the compactor), `review.spec_model`, `review.bugs_model`, `review.standards_model`,
`review.security_model` and `review.verifier_model` (a model slot in JSON),
`sessions.end_inactive_days` (`"1"` to `"90"`, or `"off"`), `sessions.resume_at_reset` (`"true"` or
`"false"`), `sessions.remind_unanswered_minutes` (`"1"` to `"30"`, or `"off"`), `workspaces_folder` (a folder under the home, `~/…`, holding `<project>`),
`update.check` (`"automatically"` or `"never"`) and `connections` (a JSON list of declarations
reached over `https://`, each `{"name", "about", "url", "only"?, "except"?, "client_id"?,
"enabled"?}`). Then the guidance and the rest of "Shared, personal" (#1461): `rules`,
`judge.guidance`, `compaction.guidance`, `review.guidance` and `review.guidance.<check>` (`bugs`, `standards`, `security`), each the text of the file it stands for, within that file's
limit (8,000 characters for the rules, 4,000 for the others); `tool_results.limit` (`"4000"` to
the largest limit, or `"off"`), `tool_results.unchanged`, `tool_results.outline` and
`tool_results.filters` (`"true"` or `"false"`), `appearance.shade` (`"light"` or `"dark"`);
`review.passes`, the JSON text of what `extension.set` takes for it
(`"[\"bugs\"]"`); `new_session_title_rule` (#1889), the title rule of sessions as
`provider.set_new_session_title_rule` takes it, one line of at most 500 characters. A guidance,
and the title rule, is free text: one that holds a secret (a vault entry's value, a token, what
masking would change) is `refused` ("holds a secret: keep secrets in the vault and name the entry
instead"), and a machine that receives one drops it.

- `settings.shared` answers `{"all", "own", "ignored", "defaults"}`: all machines' values by name
  (`null` without a hub), the names among them this machine holds itself (a connection it
  declares otherwise as `connections.<name>`; a judge or compactor Flottille picked is none; a
  guidance file of only spaces is none; a `rules.md`, even empty, is this machine's "no rules"), why each value it cannot follow is ignored here, by name
  (a provider not ready, a model it does not offer, a `tool-results.toml` or `appearance.toml` of
  its own it cannot read, which fails that value alone), and Flottille's default of each value of the
  guidance and the rest, as its value says it (what the window's All machines shows while none
  is shared).
- `settings.check {values: {<name>: <text>}}` answers `{}` when `settings.share` would take each
  value sent alone, and is `refused` with the first it would refuse, and why (its name, its
  check, a secret it holds, a size larger than the hub keeps): the window checks a section whole
  before it shares any of its values, each in a request of its own.
- `settings.share {values: {<name>: <text>}}` sets values of all machines, an empty text clearing
  one. Only as a request signed by the user's device, as `about.share`; `refused` for a name that
  is none, a value the setting would refuse, a workspaces folder that is not under the home, a
  connection that names a vault entry, a program or a plain address. Answers as `settings.shared`,
  with `hub` as `about.share` says it.
- A hub names the values it keeps in its welcome (`names`); one of before #1525 names none, and
  keeps only About you and the settings a machine often overrides. A value such a hub does not
  keep is no value of all machines: `settings.share` writes it as this machine's own (as the
  setting's own method does: `rules.set`, `judge.set`, `review.set`, `extension.set` and the
  others), gives it to no hub (an empty text drops this machine's own), and answers `hub: "old-hub"`: the hub is never asked what it does
  not keep, so such a value emits no `settings.share_refused`.
- `settings.use_all {names}` drops this machine's own value of each name (one of `own`), which
  follows all machines again, and answers as `settings.shared`.

A value of all machines this machine takes or changes, and an own value dropped, emits
`settings.shared_changed {names}`, and each setting it changes emits its own change
(`provider.new_session_changed`, `compaction.changed`, `sessions.changed`, `rules.changed`,
`judge.changed`, `review.changed`, `tool_results.changed`, `appearance.changed`,
`extension.changed` and the others; the judge's model only `settings.shared_changed`,
`provider.judge_changed` being this machine's own choice). No tool of an agent reads or writes
them.

`rules.show`, `judge.show`, `review.show` and `compaction.show`'s `guidance` say `source: "all"`
while this machine follows all machines' text, having none of its own. A machine's own value of
the rest is what its file says: `tool-results.toml` and `appearance.toml` hold only what the user
chose there (`tool_results.set` and `appearance.set` write what they are given, even the same as
all machines', which the window sends only once the user changed it); in such a file written before (#1525), the default limit and the dark shade are no
choice, and all machines' value applies over them.

### The judge methods

`judge.show`, `judge.set` and `judge.reset` read, write and reset the Auto judge's guidance
(`docs/design.md` §7.1): how it weighs a call, the part of its instructions the user edits. The
user's is `judge.md` in Flottille's configuration folder, absent while Flottille's default
(`crates/flottille/roles/judge.md`) holds. It is read at each judgement: a change reaches the next
one. The guidance sits between two fixed parts of the judge's instructions
(`crates/flottille/roles/judge-base.md`), and it changes nothing of what reaches the judge (base
calls never do) nor of what its answer may be (`allow` or `ask`).

- `judge.show` answers `{"text", "source", "error", "default"}`: the guidance the next judgement
  follows, its `source` (`default`, or `global` for the user's), why the judge cannot follow the
  user's (`null` when it can), and Flottille's default. `judge.md` that cannot be read, is not a
  regular file, is not UTF-8 text or holds more than 4,000 characters is an `error`, `text` being
  what of it could be read (no more than 4,000 characters can take is ever read): until it is
  fixed, every judgement fails with that reason, and so asks. A `judge.md` of only spaces is the
  default, as an empty `judge.set` is.
- `judge.set {text}` writes the text and answers as `judge.show`. `refused` above 4,000
  characters. An empty text, or only spaces, resets it as `judge.reset` does.
- `judge.reset` removes the file and answers as `judge.show`.

Each emits `judge.changed`. The user's door alone reaches them: no tool of an agent does.

### The compaction methods

`compaction.show`, `compaction.set`, `compaction.set_guidance`, `compaction.reset_guidance` and
`compaction.noticed` read and keep Flottille's own compaction (`docs/design.md` §5.8):
`compaction.toml` of Flottille's configuration folder, and the compactor's guidance in
`compaction.md` beside it, absent while Flottille's default (`crates/flottille/roles/compaction.md`)
holds. The guidance sits inside a fixed text (`crates/flottille/roles/compactor-base.md`).

- `compaction.show` answers `{"compactor", "summary", "automatic", "threshold", "maximum", "kept",
  "guidance"}`: who writes the summary (`compactor`, the default, or `agent`: the agent's own
  handoff, `docs/design.md` §5.8, 7), the compactor `{"provider", "model", "effort", "picked"}` (`model` and `effort`
  only when chosen, `picked` only while the user has not seen the notice of a compactor Flottille
  picked) or `null` for none, whether it compacts by itself (default `true`), the threshold in
  percent of the context window (default 70), the maximum size in tokens (`null`, the default, is
  no ceiling), the tokens kept word for word (default 20000), and the guidance as `judge.show`
  gives the judge's (`{"text", "source", "error", "default"}`). A user who never chose gets a
  compactor picked first, as the Auto judge is (`provider.set_judge`): the smallest model of the
  first provider enabled, installed and signed in among those Flottille lists, written once with
  `picked = true` and said once with `compaction.changed`. `invalid-config` when the file holds
  an unknown key or a value out of its range. It also gives the two triggers around the prompt
  cache's expiry (`docs/design.md` §5.8, 6): `before_expiry` (default `false`), `margin` in
  minutes (default 5), `after_expiry` (default `true`), `minimum` in tokens (default 50000), and
  `lifetimes`, each provider's cache lifetime in seconds, `null` where it is not established.
- `compaction.set` takes any of `compactor` (`{"provider", "model", "effort"}`, or `"none"`),
  `summary` (`"compactor"` or `"agent"`), `automatic` (a boolean), `threshold` (50 to 95), `maximum` (a number of tokens from 20000, or
  `"none"`), `kept` (0 to 50000, and never more than a quarter of the size that compacts the
  agent), `before_expiry` and `after_expiry` (booleans), `margin` (1 to 30 minutes) and `minimum`
  (0 to 1000000 tokens); what is left out stays. It answers as `compaction.show`;
  `invalid-params` for anything else, `not-found` for an unknown provider. `compactor = "none"`
  is a choice: no compactor is ever picked again. `compactor = "pick"` (the window's switch
  turned on) writes the one Flottille picks for a user who never chose, not marked `picked`, or
  else the first provider enabled, installed and signed in on its default model; `unavailable`
  when none is.
- `compaction.set_guidance {text}` writes the guidance (`refused` above 4,000 characters; an
  empty text resets it); `compaction.reset_guidance` removes it. Both answer as
  `compaction.show`.
- `compaction.noticed` drops `picked`: the user saw the notice.

Each that changes something emits `compaction.changed` with what `compaction.show` answers. The
user's door alone reaches them: no tool of an agent does.

### The developer methods

`developer.show` and `developer.set` read and switch the developer mode (`docs/developer.md`): a
log of what the daemon decides and why, `log = true` in `developer.toml` of Flottille's
configuration folder.

- `developer.show` answers `{"log", "file", "timings", "timings_file"}`: whether the log is
  written, as the file says now (read again, the daemon follows it), and the log's path; whether
  the timings are recorded (`timings = true`, `docs/developer.md`, "Timings"), and their file's
  path. `invalid-config` when the file cannot be read, or its `log` or `timings` is not `true` or
  `false`.
- `developer.set {log?, timings?}` writes the file, each switch not given as it was (off when the
  file could not be read: the switch repairs it), and answers as `developer.show`.
- `developer.timings {since?}` answers `{"file", "window_file", "summary", "text"}`: the summary of
  the daemon's and the window's timings files (of their last `since` milliseconds when given):
  `summary` is `{"lines", "where", "actions", "methods", "lock_wait_ms", "lock_held_ms",
  "store_ms", "store_accesses", "slow_frames", "frames", "event_waits", "carried"}` (`carried`: `{"count",
  "machine_ms"}` of the requests carried to another machine), `text` the same in lines, as
  `flottille timings` prints them.

`developer.set` emits `developer.changed` (`{"log", "timings"}`). The user's door alone reaches
them: no tool of an agent does.

The findings agents filed about Flottille itself (`docs/developer.md`, "The findings") are read and
marked by four more, whether or not the mode is on:

- `developer.reports` answers `{"findings": [...]}`, each `{id, kind, title, expected, count,
  first_at, last_at, filed, occurrences: [{id, at, session, called, happened, differs, task}]}`
  (`kind` `bug`, `friction` or `idea`), the oldest first.
- `developer.report_filed {id, issue}` marks a finding filed with its issue's address and answers
  `{id, filed}`; `not-found` for a finding there is not, `invalid-params` for an empty address.
- `developer.reports_export` writes the open findings of `developer.reports`' answer (those with
  no `filed`) to `findings.json` in the state folder (`$XDG_STATE_HOME/flottille/`) and answers
  `{file, count}`, `count` being how many it holds.
- `developer.report_issues` answers `{"issues": [{id, issue, state, fixed_in}]}`, one for each
  filed finding: `state` is `open` or `closed` as the issue's forge says it, `fixed_in` the version
  of the first **stable** release that holds the merge of the pull request that closed it (drafts
  and pre-releases are not looked at; the releases before it are known not to hold it), both `null`
  when Flottille cannot tell (the address is not `https://github.com/<owner>/<name>/issues/<n>`,
  the forge cannot be reached, the issue was closed by no merged pull request, no stable release
  holds it yet). It reads through the user's own `gh`, the list of a repository's releases once
  for all its findings, and keeps what it read for 30 s; it never fails for a forge that does not
  answer.

An agent's report, and the marking, emit `developer.reported`.

### The update methods

The update of Flottille from the window (`docs/releases.md`, "Updating"): the daemon checks the
channel `flottille update` follows, at its start and every 6 hours while `check` of `updates.toml`
in Flottille's configuration folder is `"automatically"` (the default, Check only) or `"install"`
(`"never"` makes no request at all). With `"automatically"` it downloads or applies nothing unless
asked; with `"install"` it downloads each new build as soon as it sees it and restarts once idle.

- `update.show` answers `{"version", "full", "build_channel", "commit", "channel", "branch",
  "check", "latest", "failed", "checking", "staged", "installed", "downloading", "download_failed",
  "cannot_install", "restart", "holds", "refused", "stops"}`: this build's version alone, its `--version` whole, the channel it was built on and
  its commit; the channel checked (and an alpha's branch); `"automatically"`, `"install"` or
  `"never"` (an `updates.toml` that cannot be read is `"never"`, and `failed` says why); the
  channel's latest build when it is newer than this one; why the last check failed; whether a
  check runs; the version staged beside the binary; the version of a newer build installed at the
  daemon's path while it ran from the file it replaced (null otherwise), which a restart applies
  as it does a staged one; the download's `{"done", "total"}` in bytes
  (`total` null when the server does not say it); why the last download failed; why this
  machine cannot install an update by itself (no build published for its system, or a folder of the
  binary Flottille may not write; null when it can); `"idle"` while a
  restart waits for Flottille to be idle (asked once, or by `"install"`); what this daemon's start refused of a staged build, or why the restart before it could not start the daemon again; and the
  sessions a restart stops, `[{"id", "title", "project"}]` (each root whose agent or one of its
  sub-agents has a process, whatever its state), oldest first. The download's progress is told at
  most once a second.
- `update.set {check?, channel?}` (at least one) writes `updates.toml` (`check: "automatically"`
  or `"install"` checks at once, and `"install"` downloads what it finds) and/or remembers the channel, `"stable"`, `"beta"` or `"next"` (what `--channel` keeps, an
  alpha's branch forgotten; checked at once, whatever `check` says), and answers as `update.show`.
  An alpha or an rc is refused: `flottille update --channel alpha --branch <name>` chooses
  an alpha. `update.show` says `channel` and `branch`, and `ahead_of`, the channel's latest build
  when this one is newer than it (a beta or a next kept above the latest stable), and `no_next`,
why the next channel has no build now (`there is no next version right now (its line is in beta
X)`): its state, not a failure of the check.
- `update.check` checks once now, whatever `check` says; its answer says `checking`, until it ends.
- `update.download` downloads the latest build and stages it beside the binary; it answers at once
  and says the rest in `update.changed`.
- `update.cancel` stops the download that runs, leaving nothing staged, and answers as
  `update.show`; a cancelled download is not a failure (`download_failed` stays empty). With no
  download running it changes nothing.
- `update.restart {when}`: `"now"` stops the daemon (its agents stop, and are resumed as after
  any restart) and starts it again from its binary, which applies the build staged; `"idle"` does
  it once idle: no agent's turn, no run going (an agent's or the user's, a task that keeps running
  included: a stop marks it interrupted; a service of the machine stops with the daemon and does
  not count), no review starting or running, no setup step or workspace being made, no download,
  no hold; a session that only waits for its user does not hold it back. `nothing-staged` when no
  build is staged and none newer is installed at the daemon's path. A restart Install when idle asked is cancelled by `update.set` of another
  `check`; one the user asked stays.
- `update.hold` holds the update back for as long as the connection it is asked on stays open, or
  until `update.release` on it: a window takes one, on a connection of its own, while any of its
  dialogs is open (Settings and a project's settings, open as modals, excepted: each edit in them
  is a dialog, which holds; What's new excepted: it holds no input and would hold back the install
  it describes), and takes it again when that connection is lost, on a connection that never starts
  a daemon. `update.show` says
  `holds`, how many connections hold it.

Each change emits `update.changed` with what `update.show` answers. `update.download`,
`update.cancel` and `update.restart` are `drive`, asked by a `runner` alone: the user updates a
machine from another one (`docs/remote.md`, "The version"), from no phone. They name no version:
the machine takes the next build of its own channel. The user's door alone reaches them: no tool of
an agent does.

### The what's new methods

What changed since the version the user last ran (`docs/releases.md`, "What's new").

- `whatsnew.show {since?}` answers `{"version", "since", "seen", "fetching", "failed", "groups",
  "highlights", "all"}`: this build's version; the version that ran before it, which the changes
  are counted from (null when nothing is new: the first version run, the same one again, a step
  back); whether the page was opened since this build runs; whether the notes are being read; why
  they could not be read (null otherwise); and, null while the notes were not read, the notes
  `groups`, `[{"key", "title", "changes": [{"text", "pr", "url"}]}]`, the `highlights` (lines
  written by hand for a release, none for a beta), and `all`, the raw list of subjects,
  `[{"key", "title", "scopes": [{"scope", "changes": [{"text", "pr", "url"}]}]}]`. The notes are
  those of `tools/changelog.sh`'s areas (`remote`, `window`, `agents`, `tools`, `projects`,
  `other`, then `fixed`), those with a note; `all` has the changelog's types (`breaking`,
  `features`, `fixes`, `performance`, `other`), the scopes alphabetical and the lines without one
  (`scope` null) last. Each line is once however many releases list it, the oldest first; `pr`
  and `url` are null when the line names no pull request. The body of a release made before the
  notes has only its subjects: each is a note of `other`, with a capital and no scope. With
  `since`, the changes are counted from that version instead, read now from the releases whatever
  `check` says and not kept (`unavailable` when they cannot be read, `invalid-params` when `since`
  is no version).
- `whatsnew.seen` records that the page was opened, or dismissed without opening it, for good:
  the window's mark goes.
- `whatsnew.fetch` reads the notes the daemon lacks now, whatever `check` says, and answers as
  `whatsnew.show`; the rest comes in `whatsnew.changed`.

`whatsnew.seen` and `whatsnew.fetch` emit `whatsnew.changed` with what `whatsnew.show` answers.

### The extension methods

`extension.list` and `extension.set` read and switch the extensions (`docs/extensions.md`):
`[<name>]` of `extensions.toml` in Flottille's configuration folder, with `enabled` and the
extension's settings, and a project's own switch and values under `[extensions.<name>]` of its
file. Both files are refused key by key: an unknown extension, an unknown key, a value of the wrong
kind, naming the key at fault. An extension is off by default; once on, a project-scoped one is on
in every project, off in a project whose switch says `enabled = false`, and off everywhere while it
is off globally, the projects' switches kept.

- `extension.list` answers `{"extensions", "errors"}`: for each extension `{"name", "title",
  "sentence", "switch", "usage", "scope", "on_by_default", "place", "enabled", "error",
  "settings", "projects", "guidance", "guidance_parts", "commands"}`, `switch` the label of its
  switch (what it does: `Review changes`), `usage` the line that says where and how it acts
  (`**` around the words found elsewhere in the window), `place` `{"icon", "line", "order"}` of its row of Settings' Features
  (a Lucide icon by its file name, the line that says what it is for, its place among the rows),
  `enabled` being the global switch, `error` why `extensions.toml`
  cannot be used (`null` when it can; the extension is then off), `guidance` whether it has one
  (`<name>.show`, below), `guidance_parts` the parts of that guidance (Review's
  `["bugs", "standards", "security"]`, `[]` for none), `commands` the words of its composer commands (`["review"]`),
  `settings` each `{"key", "label", "hint", "kind", "per_project", "value", "set", "source",
  "default"}` with its global value, `source` saying where it comes from (`global` this machine's
  own, the only case `set` is true; `all` all machines', for a setting they share and this machine
  sets none of; `default`), `kind` being `"model"` (a slot,
  `{"provider", "model"?, "effort"?}`, `null` for the extension's own choice), `"switch"` (`true` or
  `false`, the setting's default when none is set: `false` for Review's `auto_on_pull_request`,
  `true` for its `agents_start`), `{"subset": [...]}`
  (some of those values, in their order); `default` is `null` except for a `"model"` slot, where it
  says what the slot gives left unset, `{"rule", "gives"}`: `rule` the extension's rule in words
  (`"One size smaller"`) and `gives` each provider enabled and ready now (`{"claude": "sonnet"}`)
  with the model the extension runs on for it, `null` when the provider has not said what it
  offers or offers no such model (it runs on its own). A client says these words and holds no table
  of models of its own; and
  `projects` each `{"project", "enabled", "switch", "settings", "error"}`: whether it is active
  there, the project's own switch (`null` when its file says none) and values. `errors` names the
  projects' `[extensions.<name>]` of an extension Flottille does not know.
- `extension.set {name, project?, enabled?, settings?}` writes the switch and the settings
  (a setting `null` goes back to its default), globally or in the project's file, the rest of the
  file kept; answers the extension as `extension.list` does. `not-found` for an unknown extension,
  `refused` for a key or a value the declaration does not take, `invalid-config` while the file
  cannot be read.

- `extension.act {name, action, …}`: a gesture of the user (the Action trigger), answered by the
  extension's method of that action with the other parameters, as if called by its name
  (`extension.act {"name": "review", "action": "start", "agent"}` is `review.start`). `refused`
  for an action the extension does not declare, naming those it does.

- `<name>.show {part?}`, `<name>.set {part?, text}`, `<name>.reset {part?}`: the guidance of an
  extension that has one (Review's: `review.show`…), `$XDG_CONFIG_HOME/flottille/<name>.md`,
  absent while Flottille's default holds. Each answers `{"text", "source", "error", "default"}` as
  `judge.show` does, and `set` and `reset` emit `<name>.changed {part?}`; `set` with an empty text
  resets it, and refuses a text over the extension's limit (Review: 4,000 characters). With
  `part`, one of the parts the extension names (`guidance_parts`; Review's checks), the same for
  `$XDG_CONFIG_HOME/flottille/<name>-<part>.md` (`review-bugs.md`): no default (`text` and
  `default` empty, `source` `default`, while it has none), absent while empty, the same limit; a
  part it does not name is refused, naming those it does.

`extension.set` emits `extension.changed`; turning an extension on or off globally gives each
running session of every project the tools its role has now, before the answer (`docs/tools.md`,
"When the tools change"), and a project's own switch does the same through its file. The user's
door alone reaches these methods: no tool of an agent does.

### The connection methods

Connections' own (`docs/extensions.md`, "Connections"), the user's door alone: no tool of an agent
reaches them. A connection is answered as its declaration (`name`, `about`, `enabled`, `command`
or `url`, `env`, `headers`, `only`, `except`, `client_id`, `idle_minutes`) with `tool`, `state` (`off`, `awaiting
review`, `cut off`, `signed out` or `ready`), `review_due`, `cut_off` (what changed, or `null`),
`cut_off_at` (when it was seen, in milliseconds, or `null`),
`signed_out` (why it must sign in again, or `null`), `running`, `failing` (why its
server did not start, or `null`), `server` (`{name, version}` as accepted) and `actions` (`[{name,
setting}]`, `setting` being `judged`, `passes`, `asked` or `off`).

- `connection.list` answers `{"enabled", "error", "connections"}`: Connections' switch, why
  `extensions.toml` cannot be used, and each connection: those this machine declares, then all
  machines' of the names it declares none of (`all` true for a name all machines share,
  `from_all` true for one all machines declare and this machine does not).
  Each of its `actions` is `{"name", "setting", "group", "classed"}`, as `connection.review` says them.
  `connection.edit` of one of all machines declares it here, as this machine's own;
  `connection.remove` of a `from_all` one is `refused`.
- `connection.add {name, about, command | url, env?, headers?, only?, except?, client_id?,
  idle_minutes?, enabled?}` declares
  one under `[[connections.server]]` of `extensions.toml`, checked key by key as the file is; `env`
  and `headers` name vault entries (`{"TOKEN": {"vault": "<entry>"}}`), each of every project
  (an entry tied to one project is `refused`); a `url` is `https://`, or `http://` on this machine.
  With Connections on and the connection enabled, the daemon then starts its server, reviews and
  accepts what it announces exactly as `connection.review` and `connection.accept` would, every
  action `judged`, before it answers: the answer's `state` is `ready` and `actions` lists them. A
  server that does not start leaves it `awaiting review`, `failing` saying why; the answer comes
  once the server has listed its tools or failed to (30 seconds at most). `given` says whether
  this very call pinned it. One added while the extension or the connection is off is pinned when
  it is turned on, by `extension.set {name: "connections", enabled: true}` (whose answer then has
  `given`, the names of the connections it pinned) or by `connection.edit {enabled: true}`; so is
  one whose sign-in (`connection.login`) ends well.
- `connection.edit {name, …}` replaces the keys given (`null` removes one, and so does an empty
  `client_id` or `idle_minutes`, which a client that cannot send a `null` uses; a command drops the URL
  and the other way round). An edit of the command, the URL, `env`, `headers` or `only` is pinned
  again as `connection.add` pins, the settings of the actions that did not change kept, with
  `given` in the answer; but not when the connection is cut off (its diff is read first) or off,
  and not when it has a pin and its server now announces more than another version (instructions
  or an action changed): it then waits `awaiting review` with the diff, and `given` is false.
  `about`, `except`, `client_id` and `idle_minutes` (how long a browser it drives is kept with no
  call, 1 to 120 minutes) change nothing of the pin; `enabled: true` pins one that was
  off the same way.
- `connection.remove {name}` removes it, stops its server and forgets what was accepted, and its
  sign-in's tokens.
- `connection.login {name}` begins the OAuth sign-in of a URL connection
  (`docs/reference/mcp-authorization.md`): the daemon finds the server's authorization server,
  registers itself with it unless `client_id` is declared, listens on a loopback redirect for five
  minutes, and answers `{"name", "url"}` at once, `url` being the address the client opens in the
  user's default browser (the daemon opens nothing). How the sign-in ends comes as
  `connection.signed_in` or `connection.sign_in_failed`; signing in again begins anew and drops the
  one that waited. `unavailable` when the server asks for no sign-in, publishes no metadata, or
  its authorization server cannot be used (no PKCE `S256`, no way to get a client id); `refused`
  for a command.
- `connection.browsers {tree?}` lists the browsers the agents drive that are open (#1691,
  `docs/extensions.md`, "The browser in the window"), those of the session of the root `tree` alone
  when it is given, each with that session's own tabs alone (#1937: a tab an agent of its tree
  acted in; a browser where it has none is left out; the card's `title`, `url` and `picture` are
  its tab where an agent of it acts, `current`), each tab's `agents` the agents of that tree
  that acted in it (every one, with no `tree`), agent-browser's card its `owners` instead: `{"browsers": [{name, session, title, url, shown, picture, width, height,
  changed_at, why, lost, live, tabs, agents, roots}]}`, one per browser of a connection that is open (`session`
  `default` for its first, else the session an agent named, `docs/extensions.md`, "Several
  browsers"; for agent-browser's adapter, one per session of agent-browser's open in its one
  browser, `shown` `null` but for its server's own). `picture` is a small JPEG in base64 the daemon took
  through the server (`null` until one is),
  `why` what it followed (`after click`), `lost` what the last switch between shown and headless
  did not carry across. `tabs` (#1801) are its tabs in the browser's order, `[{id, title, url,
  current, picture, width, height, changed_at, why, agents}]`, `id` the daemon's own, kept while the tab
  is open, `current` the one the agent acts in; the card's own `title`, `url` and `picture` are
  the current tab's. Agent-browser's cards list none (`[]`), as a machine of before: the card is
  its one page. Each root's line of `agent.list` says how many are open for its session
  (`browsers`), those its children drive on other machines included, as their ghosts' lines say
  them there (#1716, `docs/remote.md`, "What a machine may send", `ghost`); when one of those
  changes, this machine says `connection.browser {agent, open, listed: true, roots, agents}` for
  the root, as for a browser of its own, `agent` the child that drives it. A machine of before serves no ghost of a child: its
  browsers are not counted on the root's row.
- `connection.show_browser {name, session?, shown, tab?}` shows a browser of the connection (`session`,
  its first when left out) on the screen of
  the machine it runs on (`shown: true`) or hides it: it is started again in that mode, as the
  agent's `headed` does, this visit's session cookies and storage carried across by the daemon
  alone and the page it was on opened again, the tab `tab` of its card's when given (#1937: the
  window gives the session's own, never the browser's current one when that is another
  session's); its agents are told. That browser alone: the
  connection's others stay as they are. `refused` when the connection has no browser open, when
  its browser was closed meanwhile (it is ended, nothing started) or cannot be told to run
  (nothing changed), when it cannot be shown there (no display: the browser runs on as it was), or
  when the switch closed it and could not start it again (said closed), and when `session` is no
  session's name. Answers `{name, session, shown}`.
- `connection.refresh_browser {name, session?}` has the daemon look at a browser of the
  connection again (`session`, its first when left out: its
  title, its address, its picture) while its server runs and no call holds it; it answers at
  once, and the card's change comes as `connection.browser`. The window no longer asks it: its
  larger view is live (`connection.browser_frame`).
- `connection.browser_frame {name, session?, tab?, after?, viewer?}` reads the live view of a browser of the
  connection (#1734, `docs/extensions.md`, "The live view"), of its tab `tab` (an `id` of its
  card's `tabs`, #1801; left out, the page last opened), whichever the agent acts in, which it
  never selects; `refused` while another window views another tab of the same browser (this
  view waits until it closes): `{name, session, tab, seq, picture, width,
  height, sharp, dialog}`, the newest frame once its `seq` is above `after` (the last the window
  has), waiting two seconds at most; with none newer, the same `seq` and `picture` `null`.
  `picture` is a JPEG in base64, `width` and `height` the page's size in CSS pixels, `sharp` the
  still picture taken once the page settled (no frame for 300 ms), at the device's scale; `dialog`
  the dialog the page shows (`{type, message, default}`), else `null`. The first read starts the
  stream (Flottille's helper, on the socket Playwright MCP binds); one nobody read for ten
  seconds ends. `dialog`'s words are masked as the card's title is. A helper that fails to start
  is refused with why and started again after 1, 2, 4… seconds, 30 at most; a Playwright with no
  screencast is said so (the card's picture stays). Ten frames a second at most, the newest of those that came, whoever reads; none
  while the page does not change. Frames are in memory only: never an event, never the store.
  `refused` when the connection has no such browser open, its browser does not run, or it has no
  tab `tab` open.
- `connection.browser_input {name, session?, tab?, input, viewer?}` plays the user's input in the page of the
  live view (of its tab `tab`, as `connection.browser_frame` says it: the page the view holds,
  played nowhere once it closed, and `refused` when the view shows another tab), once the browser's turn is free (behind the agent's call or a login that holds it),
  and answers once it is played. `input` is one of `{kind: "move" | "down" | "up", x, y, button?,
  count?}` (CSS pixels of the page; `left`, `right` or `middle`), `{kind: "wheel", x, y, dx, dy}`,
  `{kind: "press", key}` (a key as Playwright names it: `Enter`, `Control+a`), `{kind: "type",
  text}`, `{kind: "paste", text}` (inserted as it is), `{kind: "resize", width, height}` (the
  page's size, 100 to 4000 pixels: the page follows without loading again), `{kind: "dialog",
  accept, text?}` (the page's dialog answered, at once, never behind the turn) and `{kind: "end"}`
  (the window `viewer`, the id it reads frames with, closed its view: once no window watches, the
  page gets back the size it had before the view, under the browser's turn, and the stream ends).
  While the page shows a dialog, only its answer is taken (the input that opened it is still
  stuck in the page). A text typed is played 20 characters at a time, each part under its own
  deadline; a part that opens a dialog (an Enter that sends a form) stops the rest, refused with
  why (the characters of that part after the Enter play once the dialog is answered).
  Nothing else: no input carries code. `refused` for any other, while the view is not open, and
  when the page did not take the input within 5 seconds: the helper is then ended with the turn
  still held, nothing queued behind it plays later, and the view starts again at its next read.
  A `viewer` device sends none (its role).
- `connection.share {name, machine, entries?}` sends the `https://` connection `name` to the user's
  machine `machine`, a runner, with the vault entries `entries` it names (`docs/remote.md`,
  "Connections"): served only as a request the user's device signed for this machine, as
  `vault.share`; answers `{"name", "machine", "entries"}` once that machine declared it. `refused`
  for a client that did not sign, a command or a URL of this machine (`the connection notes is
  this machine's own: only an https:// connection is shared`), an entry the connection does not
  name, its sign-in's tokens (`OAuth tokens are never shared: server signs in for itself`), a
  machine that runs no agent, or what the other machine refused in its words (`server has its own
  connection notes: …`); `unavailable` for a machine that is off; `not-found` for an unknown
  connection or entry.
- `connection.review {name}` starts its server as declared and answers what it announces against
  what was accepted: `{"name", "first", "declaration_changed", "cut_off", "changes", "server":
  {"pinned", "now"}, "instructions": {"pinned", "now"}, "actions": [{"name", "change" (added,
  removed, changed, unchanged), "pinned", "now", "setting", "group", "classed"}], "refused",
  "limits": [{"argument", "values", "covers", "not"}]}`. `group` is `reads`, `changes` or `final`
  (what cannot be undone, or nobody knows), and `classed` false for one nobody classed
  (`docs/extensions.md`, "The three groups"): they decide nothing. `unavailable` when the server
  does not start.
- `connection.accept {name, actions?}` pins what the last review showed under the declaration as
  it is, keeping the settings of the actions that did not change and putting each new or changed
  one to `judged`; `actions` sets some by name. On a connection already ready, it sets them alone.
  `refused` before a review.
- `connection.proposed {number}` answers what an agent's held `connections` write (`docs/tools.md`,
  "Connections") would leave, for its card: `{"number", "action", "name", "before", "after",
  "changed", "settings", "secrets", "said", "keys", "allows", "current", "why"}`, `before` and `after` being declarations as
  `connection.list` gives them (`null` for an add's `before` and a removal's `after`), `changed` the
  keys an edit changes, `settings` those a `set` gives, `secrets` where each vault entry of the
  declaration shown goes (`{"key": "env" | "headers", "name", "entry", "entry_host", "host",
  "differs", "missing", "project", "share", "to_bind", "entry_url", "origin"}`: the entry's host,
  `null` without a `url`; the connection's, `null` for a command; `differs` when they differ or it
  goes to a program; `project` the one project the entry is alone to; `share` when the user may
  share it from the request (the asking agent's own project's alone, usable for the connection);
  `to_bind` when Accept waits for the entry, usable for the connection, to be bound to the
  connection's host; `entry_url` the entry's `url`; `origin` the connection's scheme, host and
  port),
  `keys` each vault entry an `add` or `edit` names that the vault lacks, once, which its Accept is given
  with (`approval.approve`): `{"entry", "why", "host", "origin", "username", "needs_username"}`, `why`
  the agent's reason, `null` when it gave none, `host` and `origin` where it goes (`null` for a
  program, which has it in its environment; `secrets` says each place), `username` the one the agent
  said, and `needs_username` when it signs in with one nobody said (basic authentication),
  `allows` what the same Accept allows of the entries that exist, each a fact given back as it was read
  (`approval.approve`, `allow`): `{"kind": "every_project", "entry", "project"}`, the entry of that one
  project becomes every project's, and `{"kind": "address", "entry", "host", "origin", "was", "instead"}`,
  the entry, whose address is `was` (`null` for none), is sent to `host` too (`origin` is added to its
  addresses), or `instead`, when the connection leaves that address and no other one names the entry,
  `said` why the agent asks for it, in its words (`null` when it did not say),
  `review` whether the connection waits for the user's review (a server that does not start waits for
  no one): its card offers the review first, and a `set`'s Accept waits for it (`waits` says so),
  `current` whether it is still what the request says: one that is not is not done once allowed
  (`why` says why, when it can no longer be done at all; an entry that is not right yet is no such
  change), `waits`, why Accept waits, if it does, and `words`, those of the request, which its Accept
  gives back (`approval.approve`).
- `connection.share_entry {number, entry}` and `connection.bind_entry {number, entry, host}` are the
  user's **Share with every project** and **Bind it to <host>** on an agent's pending `add` or
  `edit`: the vault entry `entry`, which the request must name, is made every project's, or its
  `url` set to the origin of the request's own connection (a URL's secret line only), whose host
  must be `host`, the one the confirmation showed. `refused` for an entry the request does not
  name, one bound to another use, one another project than the asking agent's holds alone, a
  request already decided, no longer current or another tool's, a `host` that is not the one the
  daemon reads, and a worklog's entry to share; the entry's metadata as `vault.list` gives it otherwise.
- `connection.add` and `connection.edit` take `request`, the number of a pending `add` or `edit`
  of that very connection an agent asked: the user's own values are written instead of the
  agent's (the card's **Edit**), and the request is answered, the agent told what was written. It
  is decided under the file's lock before the write: one decided meanwhile (accepted) is
  `refused`, and nothing is written. Both take `keys` and `unlock`, as `approval.approve` does: the keys
  typed beside the connection, each an entry it names that the vault lacks, kept with it or not at
  all.

Each emits `connection.changed`; accepting, turning one on or off and a cut-off give every running
session the tools it has now before the answer (`docs/tools.md`, "When the tools change").

The specs, an extension of before, were removed (#2624): a `spec.*` request, of a client or a
machine of a release that had them, is `refused` with a sentence that says there are none any more.

### The review methods

Review (`docs/extensions.md`, "Review"), while it is active in the project. The review's agents
and the findings it delivers are told to the session (`docs/tools.md`, "Review").

- `review.start {agent}`: reviews the session's change, as `/review` in its composer does
  (`agent.send` of the message `/review` alone, which is never sent to the agent: it answers
  `{"agent", "after", "delivery": null, "command"}`, `command` this method's answer), the
  `review` tool and `flottille review`. Answers `{"review", "session", "pilot", "round",
  "passes", "files"}`: the pilot launched as the session's child, the passes it may run, the files of the diff. `refused`, before any agent
  starts, while Review is off in the project, for a child or an ended session, for a session in
  the project folder, while a review of the session runs, when the diff from the base is empty
  (or, in a second round, nothing changed and no finding is open), after two rounds, and at the
  children cap. Also `extension.act {"name": "review", "action": "start", "agent"}`.
- `review.stop {agent}`: stops the reviews of the session `agent` that run, or, when `agent` is one
  of a review's own agents, that review: its pilot, its passes and the commands they run, all ended
  once it answers. `{"session", "stopped"}`, each `{"review", "round", "pull_request" (its number,
  `null` for the session's change), "agents" (`{"agent", "kind", "pass"}`), "runs" (`{"run",
  "line"}`), "found", "verified" (the verifier had reported)}`, `found` what the passes had found: each
  one's report, or the last thing it said, 20,000 characters in all. `starting`, beside `stopped`,
  says that another review of it is starting, which `review.stop` stops once it runs. It is kept as the review's `summary` and delivered to the session, and its lead is told.
  `refused` when none runs, saying so when one is starting. `agent.send` of the message `/stop-review` alone does the same, the
  `review` tool and `flottille review <session> --stop` too, and so does `agent.stop` of the pilot.
- `review.list {session? | project?}`: `{"reviews"}`, each `{"review", "project",
  "session", "workspace", "pilot", "round", "state", "passes", "passes_done", "files",
  "changed", "summary", "why", "started_at", "ended_at", "agents", "delivered", "findings"}`:
  `state` `running`, `done`, `failed` (its pilot ended without reporting, `why`) or `stopped`
  (`review.stop`, `why` saying who did), `summary` then what its passes had found, `changed` what
  changed in the workspace during it, `agents` its pilot and passes (`{"agent", "kind", "pass"}`),
  `findings` those it kept, each `{"id", "review", "severity", "confidence", "file", "lines",
  "text", "case", "status", "settled_in"}`. Nothing of a project where Review
  is off: its data stays for when it is on again.
- `review.finding {session, finding, status}`: the user marks a finding `open`, `fixed`,
  `dismissed` or `settle` (to settle with them); emits `review.finding_changed`.
- `review.show {part?}`, `review.set {part?, text}`, `review.reset {part?}`: its guidance (above),
  shared by every agent of a review; with `part` (`bugs`, `standards`, `security`), a
  check's own instructions, which that check's agent reads after the shared guidance, in a block of
  its own. A check's instructions that cannot be read whole fail that check alone: `run_pass`
  refuses it, saying it did not run and naming the file, never its content.

### The appearance methods

`appearance.show` and `appearance.set` read and keep the window's appearance (`docs/design.md`
§10): `theme` and `shade` in `appearance.toml` of Flottille's configuration folder, so that every
window and a restart show the same colours.

- `appearance.show` answers `{"theme", "shade"}`: `theme` is `omarchy` (the desktop's Omarchy
  theme, followed live) or `flottille` (Flottille's own palette), `shade` is `light` or `dark`
  (Flottille's, also used when Omarchy is chosen and no Omarchy theme can be used). With no file,
  `omarchy` and `dark`. `invalid-config` when the file cannot be read or names another word.
- `appearance.set {theme?, shade?}` writes what it is given, this machine's own choice, and
  answers as `appearance.show`; `invalid-params` for another word.

`appearance.set` emits `appearance.changed` with what it answers. The user's door alone reaches
them: no tool of an agent does.

### The tool results methods

`tool_results.show` and `tool_results.set` read and keep the limit above which a tool result is
cut at the source (`docs/tools.md`, "Long results"): `limit` in `tool-results.toml` of
Flottille's configuration folder; and whether `fs_read` says a page is unchanged instead of
sending it again (`docs/tools.md`, "Files"): `unchanged`, `true` or `false`, false when it is
absent (off until what it saves is measured, `docs/tools.md`, "Files"); whether `fs_read` gives
the outline of a source file when it is asked (`docs/tools.md`, "Files"): `outline`, `true` or
`false`, true when it is absent; and whether the output of the commands an agent runs is filtered
before it reads it (`docs/tools.md`, "Filtered command output"): `filters`, `true` or `false`,
true when it is absent.

- `tool_results.show` answers `{"limit", "unchanged", "outline", "filters"}`: a number of
  characters, or `"off"` when results are returned whole (with no file, `8000`), and three
  booleans. `invalid-config` when the file cannot be read, names another key, holds a `limit` that
  is neither `"off"` nor a whole number from 4000 to 40000, or an `unchanged`, an `outline` or a
  `filters` that is not a boolean.
- `tool_results.set {limit?, unchanged?, outline?, filters?}` takes a number of characters or
  `"off"` and the booleans, any of them, keeps what it is not given as the file says, writes the
  file (what this machine chose: `limit = 16000` or `limit = "off"`, `unchanged = true`, `outline
  = false`, `filters = false`) and answers as `tool_results.show`; `invalid-params` for anything
  else, a number out of the range and no field given included (a client leaves null fields out,
  so `"off"` is a word). A key the file leaves out follows all machines' value
  (`tool_results.limit`, `tool_results.unchanged`, `tool_results.outline`, `tool_results.filters`,
  `docs/remote.md`, "The guidance and the rest"), else the default.

The daemon reads the file at every tool call: a change applies to the next result of every
running session. `tool_results.set` emits `tool_results.changed` with what it answers. The user's
door alone reaches them: no tool of an agent does.

### The sessions methods

`sessions.show` and `sessions.set` read and keep after how many days without activity the daemon
ends a root session (`docs/design.md` §5.7): `end_inactive_days` in `sessions.toml` of Flottille's
configuration folder; and whether a session waiting for its quota's reset is resumed at it
(`docs/design.md` §5.9): `resume_at_reset`, `true` or `false`, true when it is absent; and after
how many minutes an agent is reminded of what it asked that is still unanswered (`docs/design.md`
§5.2): `remind_unanswered_minutes`, 3 when it is absent. A key left out follows all machines'
value (`sessions.remind_unanswered_minutes`, as the other two).

- `sessions.show` answers `{"days", "resume", "remind"}`: a number of days from 1 to 90, or
  `"off"` (no file, no key, or the word), a boolean, and a number of minutes from 1 to 30, or
  `"off"`. `invalid-config` when the file cannot be read, names another key, or holds a value
  that is neither `"off"` nor a whole number from 1 to 90, a `resume_at_reset` that is not a
  boolean, or a `remind_unanswered_minutes` that is neither `"off"` nor a whole number from 1 to
  30.
- `sessions.set {days?, resume?, remind?}` takes a number of days or `"off"`, a boolean, a number
  of minutes or `"off"`, or several, keeps what it is not given as the file says, writes the file
  (`end_inactive_days = 7`, or `end_inactive_days = "off"`, then `resume_at_reset = false` or
  `true` once chosen, then `remind_unanswered_minutes = 10` or `"off"` once chosen) and answers as
  `sessions.show`; `invalid-params` for anything else, a number out of the range and no field
  given included (a client leaves null fields out, so `"off"` is a word). The window sends 7 when
  the user first turns the ending on, and 3 when they turn reminders on again.

The daemon reads the file when a check is due, at its start and about once an hour (the reminders'
delay at each sweep). `sessions.set`
emits `sessions.changed` with what it answers. The user's door alone reaches them: no tool of an
agent does.

### The workspaces folder methods

`workspaces_folder.show` and `workspaces_folder.set` read and keep where workspaces go
(`docs/projects.md`, "Where the workspaces go"): the user's default for every project
(`workspaces.toml` of Flottille's configuration folder), or, with a `project`, that project's own
`workspaces_root`.

- `workspaces_folder.show {}` answers `{"place", "path", "error", "data"}`: `place` is `data`,
  `beside` or `own`; `path` is the folder as typed with `own`, else `null`; `error` says why the
  file cannot be followed (the data folder is), else `null`; `data` is Flottille's data folder.
- `workspaces_folder.show {project}` answers `{"project", "own", "folder", "default_folder",
  "fallback"}`: its own folder as typed (`null` when it follows the default), the folder its
  workspaces are made in now, the one the default would give it, and `fallback`, why the default
  is not followed when the project follows it (else `null`). `not-found` for an unknown project.
- `workspaces_folder.set {place, path?}` keeps the default (`path` with `own` only, and needed
  then). `workspaces_folder.set {project, own}` writes the project's key where it stands, the
  file's comments kept, and removes it when `own` is left out or `null`. Both answer as `show`.
  `invalid-params` for a `place` that is not one of the three and for a folder that is not
  absolute once `~` is expanded, with the key at fault first (`path: must be absolute, not "x"`),
  and for a folder `docs/projects.md` forbids (inside a repository of the project, Flottille's
  configuration or data folder, the home folder itself, or a default without `<project>`), the
  reason first; a project's refusal is `invalid-config` and names `workspaces_root`. Nothing is
  written then.
- A folder the daemon cannot make or write as its own user is `refused` (the default's, for each
  project it would give, and a project's own), saying why: `/srv/nowhere/app: permission denied`.
  It is found by making a probe folder there and removing it, never by reading permissions, and
  the folder is never kept.

Only the workspaces made afterwards follow a change; none is moved. `workspaces_folder.set` emits
`workspaces_folder.changed` with `{"project"}` (`null` for the default). The user's door alone
reaches them: no tool of an agent does.

### The folder for projects from other machines

`travelled_folder.show` and `travelled_folder.set` read and keep where this machine makes the
projects that come with another machine's launches (`docs/remote.md`, "Which project"):
`$XDG_DATA_HOME/flottille/projects` unless the user chose a folder, kept in `travelled.toml` of
Flottille's configuration folder (`folder = "<path>"`). Settings, General has them, on this machine
or another's through "Settings of".

- `travelled_folder.show {}` answers `{"folder", "own", "default", "error"}`: the folder the next
  project is made in, the user's as written (`null` while the default is followed), the default,
  and why the file cannot be followed (the default is then), else `null`.
- `travelled_folder.set {folder}` keeps the folder (`~` is the home), or goes back to the default
  when it is `null` or empty, and answers as `show`. `refused` for a folder that is not absolute,
  holds `..`, leads elsewhere through a link, is a file, is in Flottille's configuration or state,
  or is a project's folder or inside one, naming that project. Nothing is written then.

Only the projects made afterwards go to a new folder; none is moved.

### The draft and window methods

What the user leaves in the window and has not finished, kept by the daemon so that it survives
the window and the daemon's restart and is the same in every window of the machine (`docs/design.md`
§10). The user's door alone reaches them: no tool of an agent does, and they are `Local`: a device
that follows over a link reads none of them. A draft is the user's own words: no event says one, no
log holds one, and no agent is ever given one. `draft.*` is answered by a task of its own, its
pictures decoded and written off the runtime's threads.

- `draft.get {kind, target, machine?}` answers `{"draft": null}` or `{"draft": {"text", "images": [{"mime",
  "data"}], "quotes"}}` (the pictures in base64, the quotes as `agent.send` takes them): `kind` is `session` (`target` is the agent's id, a
  session's composer) or `project` (`target` is the project's name, the first message of a new
  session). `not-found` when the agent or the project does not exist, when the session was
  forgotten (it ended and cannot be resumed, or its kept week is over) or its project is gone:
  such a composer has no draft, and the window says nothing of it. A bot's composer is a `session`'s,
  `target` the bot's id; `bot.remove` forgets its draft. `invalid-params` for another
  `kind`. `machine` names the machine the session or the project is of, when it is not this
  one's (a window that shows another machine's pages): such a draft is kept by this daemon, under
  that machine's name, and never sent to it; this daemon knows nothing of the session or the
  project there, so it checks nothing of them (no `not-found`), and a draft of this machine's own
  (no `machine`) is never the same as one of another machine's of the same name.
- `draft.set {kind, target, machine?, text, images?, quotes?}` keeps the draft, in place of the one there was, and
  answers `{"kept"}`. `images` replaces the pictures (the composer's limits hold: 20, 5 MiB each,
  png, jpeg, gif or webp); left out, those the draft has stay. `quotes` replaces the passages the
  composer quotes, each with its answer and where it was written (as `agent.send` takes them, with
  its bounds); left out, those the draft has stay. A draft with no text beyond
  blanks, no picture and no quote is forgotten (`{"kept": false}`), which is how emptying a composer is
  said. The text is 1 MiB at most. What it replaces is read and written in one transaction of the
  store (a second window's write cannot slip between them), and the pictures the old draft held
  and this one does not are removed once it commits. The same `not-found` as `draft.get` for a
  session forgotten or a project gone: a write that comes late (a pending wait, the close of a
  window) never brings a draft back.
- `draft.clear {kind, target, machine?}` forgets the draft and its pictures; a session or a project that is
  gone is forgotten all the same.
- `draft.list` answers `{"drafts": ["session:<agent>", "project:<name>",
  "machine:<machine>:session:<agent>"]}`: which composers hold one, never what.
- `window.get` answers `{"state": {<key>: <json>}}`: the window's own state, a key-value of the
  window's. The sidebar's folds are under `sidebar`: `sessions_open` and `projects_open`, whether its two
  sections are unfolded, each left out while it is as at first (unfolded); `{"projects": {<name>: <unfolded>},
  "ended": <unfolded>}`, each node as the user left it; one that is not in it keeps its default
  (a project unfolded, the "Ended" group folded). `projects` is what a window of before 0.8 folds,
  whose projects held their sessions: one of now keeps it as it is. Apart from them, a key per bot,
  `"rail:<bot>": <open>`: whether the bot's page has its rail open (open when there is none;
  `docs/bots.md`, "Its rail"), written alone so that no other window's write erases it, and another,
  `"rail-section:<bot>:<section>": <unfolded>` (`tasks`, `agents`, and the groups of its tasks, `tasks-to-do` and the others): whether that section of the rail
  is unfolded, as it is when there is none (`tasks-to-do` is folded then). `bot.remove` forgets a bot's. `"list-closed": true`, a key of its own too, is there while the user has closed the list at the
  left to its faces (`docs/design.md` §10): a window of before 0.8 does not know it, and erases
  nothing of it. A key per question whose
  card the user folded, `"ask-folded:<agent>:<ask>": true`, the ask's number on the machine of the
  agent that asks: there only while the question waits and is folded (`docs/design.md` §10, the
  dock), forgotten with its agent. Beside
  them, `"starts": {<project>: <machine>}`: the machine the user chose a shared project's sessions
  start on, this machine by its own name (#1266; `docs/design.md` §10, the project page). The user's
  arrangement of the projects (#1229) is under its own key, `arrangement`, which only an
  arrangement writes (a fold or a lead never does, so a window that only folds a project cannot
  erase what another made): `{"order": [<name>], "groups": [{"id", "name", "open", "projects":
  [<name>]}]}`, `order` the names of the projects outside any group in the order the user put
  them, `groups` in order, each with the projects it holds. A project neither names is at the end
  of the list, outside any group; a name that is no project now (a project of a machine that is
  not reached) is not drawn and keeps its place for when it is back. A window reads it when it
  opens, and at each change it reads it again (`window.get`), applies the change to that copy and
  writes the whole (`window.set`), so that a group another window made meanwhile is not erased
  (two windows writing at the very same instant can still lose one change: the read and the write
  are two requests); a window asks one change at a time, the next once the previous is answered
  (kept or refused), so that its changes are applied in the order the user made them, also when one
  has to be asked again after a lost connection; the
  answer is what the window shows from then on. A window that makes no change does not see
  another's until it is opened again (there is no event for it yet).
- `window.set {key, value}` keeps one key (`null` forgets it) and answers `{}`.
- `project.hide {name}` and `project.unhide {name}` keep, under their own key of the window's state
  (`hidden`: `[<name>]`, in the order they were hidden), which projects this machine's window does
  not show (#1526): the rows' keys, the name a project's row has in the list. Each reads and
  writes in one transaction, hiding twice is hiding once, a name that is no project (another
  machine's, not reached for now) is kept all the same, and each answers `{"hidden": [<name>]}`.
  `project.hidden` answers the same list. The three are of the machine alone (`Local`): a device
  that follows over a link reads and changes none of it, and nothing of it is sent to the machine
  that has the project. A window reads it when it opens (`window.get`, `hidden`) and asks the
  daemon at each change it makes; a hiding made elsewhere (`flottille project hide`) reaches a
  window that is open when it is opened again.

The pictures of a draft are files of the daemon's state folder (`drafts/`, mode 0700, one folder by
composer): they go with the draft, with the session that is forgotten, and with the project that
is removed, which takes the drafts of its sessions, its own and what the sidebar kept of them. At
start the daemon forgets the drafts whose session is forgotten or whose project is gone (they went
while no daemon ran), and the folders no draft names (a write that ended halfway).

### The vault methods

The user's secrets, kept by the keyring, that agents use and never see (`docs/vault.md`). No
method answers a secret, and an error about a call that carried one never repeats it. The user's
door alone reaches them: an agent's only part is the `vault` tool, which lists, and asks the user
for an entry.

- `vault.list {project?}` answers `{"entries": [{"name", "description", "url", "username",
  "project", "for", "shared_from"}]}`, by name, `for` the use it is bound to or `null` (`docs/vault.md`, "Bound to
  one use"), `shared_from` the machine of the user's it was shared from, `null` for this machine's
  own; with `project`, the entries its agents see (its own and every project's).
- `vault.set {name, secret, description?, url?, username?, project?, for?, unlock?}` keeps the secret in
  the keyring and the rest in the store, in place of the entry of that name if there is one, and
  answers the entry as listed. `for` binds it to one use (`connection:<name>`); left out, the
  entry keeps the use it has. `refused` for another use, a feature's own (`worklog:<project>`: the
  tracker's key is set in its settings), a connection's entry one project alone sees, or a bound entry given another use (naming the one it has). `invalid-params` for a secret that is not a text; `refused` for a
  name that is not letters, digits, `.`, `_` and `-` (64 at most) or a secret under 6 characters;
  `not-found` for an unknown project; `unavailable` when the keyring cannot be reached, with its
  reason, and when it is locked, in Flottille's words (`the keyring is locked: …`). With
  `unlock` (the window's Save, the user in front of it), a locked keyring is asked to unlock,
  which shows its own prompt, and the secret is written again once; left out, the locked keyring
  is answered at once, never waited for. An empty `description`, `url`, `username` or `project`
  is left out.
  With `rename`, a new name for the entry `name` (`docs/vault.md`, "Renaming an entry"), its
  keyring item moves under it inside the daemon and each connection that names it follows, all of
  it or nothing; `refused` for a name taken or one an entry cannot have.
- `vault.remove {name, confirmed?}` deletes the secret from the keyring, then the entry, and
  answers `{"removed": <entry>}`; `refused`, naming the feature and what stops working, for an
  entry bound to a feature that names it, unless `confirmed`; `not-found` when there is none; `unavailable` when the keyring refuses
  (locked), the entry then left whole.

- `vault.share {name, machine}` sends the entry to the user's machine `machine`, a runner
  (`docs/vault.md`, "Shared with another machine"): served only as a request the user's device
  signed (`docs/remote.md`, "Requests from another machine's clients"), aimed at this machine by
  its own name (`remote.machines`' `this.name`), whose signature goes with the secret for the other
  machine to check; answers `{"name", "machine"}` once that machine kept it. `refused` for a
  client that did not sign (`sharing a vault entry is signed by the user's device: …`), a machine
  that runs no agent, or what the other machine refused, in its words (`server refused: this
  machine has no keyring: …`); `unavailable` for a machine that is off (`server is offline since
  22:14`) or a keyring that cannot be read here; `not-found` for an unknown entry or machine.

Both writes emit `vault.changed`, and give the agents of every project the tools their roles have
now (`vault` is listed to an agent whose project sees an entry, or has
a connection whose `login` takes one). A set answers the open requests for that entry's name
(`set`), telling only the agents whose project sees the entry; an entry bound to a connection on
plain `http` to another machine is refused, and so is an entry an open request with
`takes_username` asks for, saved without a username.

The keys of Flottille's features (`docs/vault.md`, "Feature keys"), each by its `feature`
(`tracker:<project>`, `web:brave`), never a vault entry and never returned:

- `key.list` answers `{"keys": [{"feature", "said", "setting", "account", "state", "updated_at",
  "moved_from", "made_from", "left"}]}`, by feature: each key set (but one of a project that is
  gone), and each feature that takes one and has
  none (`state: "missing"`, with `feature`, `said` and `setting` alone). `said` names the feature
  (`The tracker of the project app`), `setting` where it is set (`{"project": "app", "at":
  "tracker"}`; the web search's `{"at": "web"}`, Settings, Features, Web), `state` `set`,
  `refused` (its service answered `401` to it the last time, or Brave Search a `422` whose code is `SUBSCRIPTION_TOKEN_INVALID`) or
  `missing`, `moved_from` and `made_from` the vault entry the upgrade moved into it or made it
  from, and `left` the entries it left in the vault, until `key.told`. A project's removal removes
  its tracker's key.
- `key.set {feature, account?, secret?}` keeps the secret in the keyring (an item of its own,
  `flottille-feature = <feature>`) and the rest in the store, and answers the key as listed. Left
  out, `secret` keeps the key the keyring holds. `refused` for a feature Flottille has no such
  key for (a project with no Jira tracker), a secret under 6 characters, a first key with no
  secret, or a tracker's key with no account; `invalid-params` for a secret that is not a text;
  `unavailable` when the keyring cannot be reached. An error never repeats the secret.
- `key.remove {feature}` deletes the secret from the keyring, then the key, and answers
  `{"removed": <feature>}`; `not-found` when there is none.
- `key.lend {feature, name, for}` makes the vault entry `name` from the key, its secret copied by
  the daemon, bound to `for`, the key's account as its username, and answers the entry as
  `vault.set` does; `refused` for a name the vault holds or a feature's own use, and for what
  `vault.set` refuses.
- `key.told {feature}` forgets `moved_from`, `made_from` and `left`: the window said them once.

Each write emits `key.changed`.

The requests agents made for an entry (`docs/vault.md`, "Asking the user for an entry"):

- `vault.asks {cursor?}` answers `{"more", "cursor"?, "asks": [{"ask", "at", "agent", "project", "name", "why", "description",
  "url", "host", "username", "for", "every", "takes_username", "edit", "joined"}]}`, the open requests,
  oldest first, the first that fit in one answer ("What one answer holds"); `ask` is the number of its `vault.asked` event, `project` the asking agent's,
  `every` whether the entry is every project's, `description`, `url`, `username` and `for` what
  prefills the form of a new entry (`null` when not given), `host` where the secret goes as the
  daemon read `url`, `joined` the agents whose ask joined it. The
  entry is set with `vault.set`, which answers the open requests for its name. An agent's
  proposed edit of an entry that exists (`docs/vault.md`, "Proposing an edit of an entry") is one
  of them, its `edit` each field changed (`name`, `url`, `username`, `description`, `project`,
  `for`, `group`) to `{"before", "after"}`, `hosts` the host of each address it adds, and the
  other fields the entry as the proposal leaves it; `edit` is `null` for a new entry. A proposed
  removal says `"proposal": "remove"` and `used_by`, what uses the entry now (`the connection
  notes`); a proposed merge `"proposal": "merge"`, `remove` the entry folded into `name`, its
  `edit` what `name` becomes, and `same_secret`, whether the two secrets are the same as the
  daemon reads them now (`null` when the keyring cannot tell), never either secret.
- `vault.ask_dismiss {ask}` closes it, answers `{"dismissed": <request>}`, and hands each agent
  `the user dismissed the request …`; `not-found` when no such request is open.
- `vault.ask_accept {ask, link?, name?, every?}` of a request to follow an address (`proposal` `follow`,
  [`follows.md`](follows.md), "Who follows") lets the agent follow it: `{"followed": name}`. When its
  `follow.id` is `null`, `link` is needed, read first and kept as `follow.add` keeps it, under `name` or the one
  asked; the request waits still when it cannot be read.
- `vault.ask_accept {ask}` applies a proposed edit as `vault.set` would save the entry with it,
  its secret kept and every check of that Save made (a refusal leaves the request open), answers
  the entry as `vault.set` does, and hands the agent `the user accepted your proposed edit …`;
  refused for a request of a new entry. A proposed removal is `vault.remove` of the entry, refused
  while a connection names it, answering `{"removed": <entry>}`; a proposed merge is `vault.merge`.
- `vault.merge {keep, remove}` folds `remove` into `keep` (`docs/vault.md`, "Merging two
  entries") and answers `{"kept": <entry>, "removed": <name>, "same_secret": <bool>}`; all of it
  or nothing.

### The remote methods

The link to the user's other machines (`docs/remote.md`, "Architecture", "The transport"), with
remote on (Settings, Machines, or `flottille remote on`, which write `[remote] on = true` in
`daemon.toml`). With it off, each is `refused` (`remote is off: turn it on in Settings, Machines,
or with flottille remote on`), but `remote.settings` and `remote.configure`; with a link that could
not start, `unavailable`, with the reason. No method answers a private key. Every link goes through
the hub: nothing listens, and no method takes or answers an address of a machine (the direct link
was removed on 2026-11-21).

- `remote.settings` (local) answers `{"on", "notify"}`: whether remote is on, and when the phone
  is told (`docs/remote.md`, "Notifications"): `away`, the default, or `always`.
- `remote.configure {on?, notify?}` (local) turns it on or off, sets when the phone is told
  (`away` or `always`; anything else is `invalid-params`), and answers `remote.settings`'. It
  writes `daemon.toml` itself (`[remote] on`, `[remote] notify`), every other key and comment kept,
  and takes the change without a restart: the link starts or stops; `notify` is read each time a
  phone may be told. A file that is not TOML is `refused` and left as it was. A `listen` given is
  not read (`docs/remote.md`, "Identity and keys"). Turning remote off keeps the pairing with the
  hub and the keys; turned on again, the same hub.
- `client.presence {focused, input?}` (local) is what a client says of the user: whether it is in
  front of them (the window focused), and `input: true` when they just gave it an input (a key, a
  click, the wheel). The daemon stamps the input with its clock, keeps it, and tells the hub
  (`{active, last_input}`, seconds since 1970), which tells the runners; it answers `{}`. The
  window says it when its focus changes and at an input, every 20 seconds at most. With remote off
  the hub is told nothing. The daemon counts the page of a focused window as in sight only while an
  input is less than two minutes old (`docs/design.md`, §11). A runner tells the phone only when no
  client of the user had an input in the last 2 minutes (`docs/remote.md`, "Notifications").

- `remote.machines` answers `{"this": {"name", "key", "fingerprint", "version"}, "machines":
  [{"name", "key", "fingerprint", "state", "since", "reason", "reached", "version", "behind"}]}`:
  this machine's member name (`null` until it is set up), its public key and its build; then each
  machine it trusts, its build as it last said it (`version`: linked, off since, or refused for
  its protocol; `null` when it said none since this daemon started) and
  `behind`, `true` when that build is older than this machine's, `false` when newer, `null` for the
  same or an unknown one (`docs/remote.md`, "The version"), its
  `state` `online`, `offline` or `needs an update`, `since` when it is so (milliseconds since the
  Unix epoch), `reason` why it is not online (`server refused the link: …`, the sentence of
  `docs/remote.md`, "The version"), or `null`, and `reached` its live link (`{"address",
  "dialled"}`, `address` being `the hub`, which every link goes through, `dialled` saying whether
  this machine dialled it; `null` while it is not linked). `hub` is the hub this machine pinned, its `url` written as a user writes it (`https://hub.example.net`: the port only when it is not the scheme's own, 80 or 443, and no trailing slash; the commands, the window and the sentences say it so) (`docs/remote.md`, "The
  hub"), `null` until it is set up: `{"url", "key", "fingerprint", "state", "since", "reason"}`,
  `state` being `connected`, `unreachable` (`reason`: `the hub at hub.example.net is
  unreachable since 22:14: …`), `reset` (`the hub's member list was reset: set this device up
  again`), `refused` (the hub has another key than when this device joined, refused this device,
  or sent a member list that does not check: the sentence says which), `needs an update`, or
  `none` before the first try; `forgotten` is `true` when the hub answered that it no longer knows
  this machine (its list was reset, or it dropped this device: `state` is `reset` or `refused`) and
  a client offers to pair again (`remote.pair {replace: true}`). Once set up, the machines it trusts are the members' machines of
  the list as last checked.

  Each machine, `this` included, also has its `role` in the list (`runner`, `controller`,
  `viewer`; `null` before the list is checked) and its `offers` (`docs/remote.md`, "Roles"):
  `{"projects": [{"name", "slots"}], "agents": ["claude", …]}`, what a runner said over its link,
  each project with its children cap minus the children that run, and each agent CLI enabled,
  installed and signed in there (its login file checked for presence only, never read); `null`
  for a machine that is no runner, and once its link ended. `this` has its member's `name`. A
  runner says it again when any of it changes; a machine that is no runner is refused it
  (`pc is a controller: only a runner offers`). Each has its `accounts` too (`docs/agents.md`, "The
  account of a launch"), `[{"provider", "name", "default", "signed_out", "limited", "until"}]`, the last
  four left out when they say nothing; `null` once its link ended, and for a machine of before. `remote.machines {project, agent?}` adds
  `offered`: the names of the runners linked (this machine first) that would take a session of
  `project` on `agent` (any agent signed in, when none is named): the project there, the agent
  signed in, a slot free.
- `remote.members` answers the member list as this machine last checked it: `{"hub", "root",
  "head", "this", "members": [{"name", "key", "fingerprint", "role", "icon", "colour", "added_by",
  "machine", "kind", "system", "version", "paired_at", "last_seen"}]}`, `head` the hash of its last
  change (what a client signs its next change after), `this` the name of the member whose machine
  this is (`null` when none is), `added_by` the name of the member whose signature added it, or
  `the hub` for a device paired, `machine` the fingerprint of the machine it declared, or `null`;
  `icon` and `colour` as the list signs them (`null` for a member added before pair mode), and what
  the hub knows of the device (`docs/remote.md`, "A device's card"): `kind` and `system` as it said
  them, `version` its Flottille's, `paired_at` and `last_seen` in seconds since the Unix epoch, each
  `null` until told. `refused` when this machine is paired with no hub.
- `vault.from_file {project, path, name?, replace?}` makes the vault entry of the file `path` of
  the project `project`, which its setup copies, so that it is shared with another machine that
  lacks it (`docs/remote.md`, "What travels"): the file is read only then, inside the project's
  folder, reached through no link, a text of 64 KiB at most; it is masked, line by line too, before
  it is kept, as `vault.set` keeps a secret, under `name` or, left out, the name a launch that needs
  it asks for (`<project>-<path>`, each `/` a `-`), bound to the file (`for`
  `file:<project>/<path>`). Answers as `vault.set`; `refused` for a path out of the project, a link,
  a folder, a file too large or not text, never with a word of what it holds, and for a name an
  entry has already: another entry's always, the same file's unless `replace` is `true`.
- `remote.launches` answers the sessions and children this machine's agents started on other
  machines (`docs/remote.md`, "A tree across machines"), as the window's tree shows them under
  their pilot: those that started a session there, not refused, not handed to the user, and not
  ended unless their last delivery was a report and the agent that started it has not ended (an
  old launch is never listed). `{"launches":
  [{"machine", "launch", "caller", "kind", "project", "title", "there", "agent", "state", "request",
  "heard", "heard_at", "at"}]}`, `machine` its name, `there` `{"project", "made", "kept"}` as that
  machine answered the launch (the project it runs in there, whether it made it for it, and
  `user` or `machine` when that project keeps its own settings or another machine's), or `null`, `caller` the agent of this machine that started it,
  `kind` `child`, `led` or `handed`, `agent` its id there, `state` `held` (waiting for the user
  there, `request` its number), `started`, or `ended` once its end came back; `heard` the kind of
  the last delivery it sent here (`child-report`, `session-turn-ended`, `child-question`…) and
  `heard_at` when, `null` before any: what the window shows as its state as last known.
- `remote.sessions` answers the sessions of every machine, light (`docs/remote.md`, "One list of
  every machine"): `{"this": [session…], "projects": [project…], "this_routines": [routines…],
  "machines": [{"name", "sessions": [session…], "projects": [project…], "routines": [routines…],
  "at"}]}`, `this` this machine's live root sessions,
  each other machine's as it last listed them over its link (`at` when), kept while it is off,
  without those whose close waits to be sent; a machine no longer among the user's is not listed.
  A project is `{"name", "remotes": [address…]}`: the projects of the machine, each by the remotes
  of its repositories, normalised (`github.com/acme/app`: no scheme, user nor port, no `.git`, the
  host in lower case), sorted, each once, `[]` when one of its repositories has no remote: two
  projects are the same one when their `remotes` are equal and not empty. A machine whose list
  came before projects were listed says `null` for them. A session is `{"id", "title", "project", "state",
  "exchanged_at", "created_at", "pilot"}`, `title` the one it was given, its launch's included, by
  which the agents of another machine name it; `shown_title` beside it, only when it is another,
  the one its machine shows it with (as its ghost says, for a session of another machine), which
  the window shows; `state` `running`, `needs you`, `waiting` or `idle`,
  `pilot` the session of the agent that leads it on that machine, or `null`; `routine` whether it
  is a routine's run the user did not write to, as its machine said it (`routines`; `false` from
  a machine of before); a `routines` entry is `{"name", "running", "results"}`, a project of that
  machine whose routines have runs under way or results with something to say not opened
  (#1893), `[]` or `null` when none or from a machine of before;
  `pilot_elsewhere` `{"machine", "agent"}` the agent of another machine that leads it, that
  machine's name and the agent's id there, as the session's machine said it (`pilots`), or
  `null`: said only of a session of that machine's own list and only naming a member machine
  other than it, and the window puts the row under that agent's only when that machine lists it,
  never under a session of this machine (`docs/remote.md`, "One list of every machine"); `line`,
  `subscriptions` and `sub_agents`, a session of another machine whose ghost this machine holds:
  what its line says of the bot that launched it, its place, what it runs on, what it is about, whom it waits on and the
  last run it followed that ended, and whether the user keeps it open (`id`, `bot`, `workspace`,
  `runs_on`, `subject`, `blocked`, `run`, `pinned`, as that machine's `agent.list` gives them, `on`
  included; a machine of before leaves `blocked`, `run` and `pinned` out), what its tree follows (the
  first 100 that `subscription.list {tree}` gives, each by `agent`, `source`, `target`, `events`,
  `expires_at` and `paused` alone) and the sub-agents those are of, with those between them and
  the session, each `{"id", "parent"}`; all three as its ghost last reflected them, left out while
  there is no ghost of it; never its
  conversation. The event `remote.sessions {name}` says that a machine's list changed.
  Between machines of two builds: `sessions` keeps its closed shape (a field a machine of before
  does not know makes it refuse the whole list), what is new beside it travels as a message of its
  own (`projects`, `pilots`, `routines`) that a machine of before refuses alone, and a machine that receives
  none of them draws the list as before.
- `remote.ghost {machine, session}` answers what this machine keeps of the session `session` of
  the machine `machine`, by its name (`docs/remote.md`, "One list of every machine"), read from
  this machine's store alone, that machine on or off: `{"events": [event…], "more", "view":
  {"tree", "requests", "asks", "subscriptions", "runs", "holds"} | null, "last": seq | null}`, `events` its
  last ones (2000 at most, oldest first) as that machine's `agent.show` gives them, numbered
  there, `more` whether it has earlier ones (read there by `agent.show {before}`), `view` what that
  machine's `agent.tree` (`agents`), `approval.list {tree}` (`requests`), `vault.asks` (its tree's
  `asks`), `subscription.list {tree}` (`subscriptions`) and `run.list {tree, ended}` (`commands`,
  as `runs`: the runs of its tree with their states and last lines, #1974; absent from a ghost a
  machine of before sent; a view whose runs that machine could not read leaves them out, and those
  kept stay, #1981) last answered, and `holds` what ties it to a ticket and to pull requests
  (`{"ticket", "branch": {"name", "repositories", "since"} | null}`, `docs/projects.md`, "Its work";
  absent from a machine of before), `last` the number of its
  last event, from which that machine's `events.watch {after}` follows it. `not-found` when this
  machine keeps none of it. It is read only: nothing of it is written by a client.
- `remote.close {request}` keeps the user's close of a session of another machine: `request` is
  `agent.stop {agent}` for that machine, signed by the client with the device key as any request
  for another machine. This machine stores it before it sends it, sends it once that machine is
  linked (now, or when it links again), and drops it from that machine's list at once; one close
  of a session is kept once. `refused` for a request for this machine, for a method other than
  `agent.stop`, for a session not named, for a name that is no machine of the user's, or when 100
  messages wait for that machine already. A local method: never over a link.
- `remote.change {change}` carries a member's signed change of the list (`flottille_link::Change`:
  a removal, a renaming, an icon and colour), signed by the client after `remote.members`' `head`.
  A member's addition is refused: a device is paired on the hub. It answers `remote.members` once
  the hub sent back a list that holds it and this machine checked it; `refused` with the hub's
  sentence, or when the hub took it and sent back no list that holds it (`The hub did not confirm this change in 10 s: …`, said with what to do: nothing was changed, try again). Every refusal of a change says what happened and what to do, never the raw cause.
- `remote.pair {code, proposed, replace?}` pairs this machine's device with the hub of `code`, what
  `flottille-hub pair` printed on the hub's host (`docs/remote.md`, "Pairing"); `proposed` is the
  card the user confirmed (`flottille_link::Proposed`: `{"key", "name", "role", "icon",
  "colour"}`), `key` the device's public key, which its client made once. The daemon reaches the
  code's hub with its machine key, pinning the hub's key the code holds, proves it holds the code's
  secret without sending it, and answers once a list came that checks back to its root and to that
  key and holds the device: `{"head", "name", "role", "added_by", "hub", "url"}`, the entry as the
  list holds it (a device that was a member already keeps its own). `refused` when the code is not
  one, when the hub has another key than the code says, when pair mode is not open or its code
  served already, when the proof does not check, or when the machine is paired already without
  `replace: true`. Its class is `Local`. `remote.machines` says what this machine proposes for
  itself, `proposed`: `{"name", "icon", "role"}` (its host's name; a laptop with a battery, a desktop
  with a screen, a server; a runner with an agent signed in, a controller otherwise).
- `remote.declare {change}` then carries the declaration of this machine (`machine`), signed by
  the device that paired after `head` (a machine declared already declares nothing again); the daemon claims it with the machine key, pins the hub
  (`remote/hub.json`) once the hub sent it back, and keeps the session. It answers `{"url", "hub",
  "root", "name"}`. `Local`.

### The tunnel methods

A run's port of another machine reached on this one (`docs/remote.md`, "Tunnels"), with remote on.
Each is `refused` with it off, as the remote methods are.

- `tunnel.open {run, port?}` aimed at a machine (`machine`, signed: "Requests from another
  machine's clients"): the machine checks it as any request, then that `run` is a run of its own
  that still runs, and that `port` is the port the run reports as its address (`run.list`'s `url`)
  or one its processes listen on, read from the system; any other is `refused` (`port 22 is none
  of run r1's`). Without `port`, the run's address, or the only port it listens on. The tunnel is
  held open by the request: its answer is `{"tunnel", "machine", "run", "port", "local_port",
  "address"}`, `address` being the `127.0.0.1:<local_port>` the carrying daemon listens on (the
  run's port when it is free there, another otherwise), and what follows on the connection is the
  `tunnel.closed` event (`docs/events.md`) when the tunnel ends: the run ended, `tunnel.close`, the
  link dropped, the device was removed, or the client's connection went. The client's connection
  ending closes the tunnel. It is a `drive` method: a `viewer` is refused (`laptop may only view: a
  controller or a runner may open a tunnel`). Never without `machine`: a tunnel is to another
  machine (`refused`).
- `tunnel.open {sign_in}` aimed at a machine: the redirect of the sign-in of the connection
  `sign_in` that waits there (`docs/remote.md`, "Connections"), instead of a run's port. Only while
  that sign-in waits, only for the device whose client began it (`connection.login` signed for that
  machine), only to its one-shot loopback listener; `refused` otherwise (`no sign-in of the
  connection notes waits on server`, `the sign-in of notes was not begun by laptop`). The answer is
  `{"tunnel", "machine", "sign_in", "port", "local_port", "address"}`, `local_port` being the very
  port the redirect names (no other: `unavailable` when it is taken here), and the tunnel ends with
  the sign-in: its `tunnel.closed` says `signed_in`.
- `tunnel.list {}` answers `{"tunnels": [{"tunnel", "machine", "run", "sign_in", "port", "local_port",
  "address", "connections", "since"}]}`: the tunnels this machine's daemon carries, `connections`
  being the TCP connections open on them now and `since` when it opened (milliseconds since the
  Unix epoch). `Local`.
- `tunnel.close {tunnel}` closes one of them, answers `{"closed": "<tunnel>"}`; `not-found` for a
  tunnel this daemon does not carry. `Local`.

### The skill methods

A project's skills (`docs/skills.md`). The daemon edits the project's file in place, the rest of it
left as written, and announces `project.changed`; a text skill's text is written to Flottille's
data folder, the file replaced at once. `not-found` for a project or a skill that does not exist,
`refused` for a skill that cannot be used, with its key. The `reference.*` methods of earlier
versions are gone.

A skill in a result is `{"name", "description", "kind", "path"}`: `kind` is `path` or `text`, and
`path` is `null` for a text. `skill.show` adds `text` for a text skill.

#### `skill.list`

`{"project"}`. The result is `{"project", "skills": [...]}`, by name.

#### `skill.show`

`{"project", "name"}`: the skill, with its text when Flottille keeps it.

#### `skill.add`

`{"project", "name", "description"}` with one of `"path"` and `"text"`. `path` is relative to the
project folder; a trailing `/` is dropped. `refused` when the name is already used, when both or
neither of `path` and `text` are given, when `path` does not exist, leaves the project folder (a
link followed) or goes through a `.git`, when `text` is empty, or when the name or the description
is not valid. The result is the skill.

#### `skill.edit`

`{"project", "name", "description"?, "path"?, "text"?}`: what is given replaces what the skill had
(at most one of `path` and `text`); a text skill made a path loses its text. Answers the skill.

#### `skill.detect`

`{"project"}`: what the project folder's `.claude/skills` holds (`docs/skills.md`, "Importing a
`.claude` folder"): `{"project", "folder": ".claude/skills", "found": [...]}`, by path. Each file is
`{"name", "path", "state", "description"?, "problem"?}`: `name` is `null` when the file does not
give a usable one, `path` is the `SKILL.md` relative to the project folder, `state` is `new` (it
can be imported), `imported` (the project has a skill of that name pointing at that file), `taken`
(the project has something else under that name) or `unusable`, and `problem` says why for the last
two. Nothing is written.

#### `skill.import`

`{"project", "names"?}`: makes the skills detected `new` into entries of the project's file that
point at their files, `[skills.<name>]` with `path`, the rest of the file left as written and
`project.changed` announced. Without `names`, every file that can be; the answer is `{"project",
"imported": [skill...], "skipped": [{"name", "path", "why"}]}`, `skipped` holding the files that
cannot be (an `imported` one is neither). With `names`, those, and a name that cannot be imported
(`imported`, `taken` or `unusable`) is `refused` with why and nothing is written; a name no file
gives is `not-found`.

#### `skill.remove`

`{"project", "name"}`: `{"project", "removed": "<name>"}`, its text removed with it.

### The workspace methods

A workspace is one worktree per repository, on one branch, prepared by the project's setup
(`docs/workspaces.md`). It is named by its project and its name. A workspace in a result:

```json
{
  "project": "app",
  "name": "login",
  "branch": "app/login",
  "folder": "/work/app-work/login",
  "project_folder": "/work/app",
  "created_at": 1792843730808,
  "state": "failed",
  "variables": {"STORE": "{workspace.path}/.store"},
  "repositories": [
    {"path": "api", "base": {"branch": "develop", "remote": "origin", "ref": "refs/remotes/origin/develop",
      "commit": "503144c9654d6762b17fd670ddc9f88aa39ecfaf",
      "fetched_now": true, "fetched_at": 1792843730790,
      "fetch": {"started_at": 1792843729905, "duration_ms": 885, "outcome": "fetched"}}},
    {"path": "lib", "base": {"branch": "main", "remote": "origin", "ref": "refs/heads/main",
      "commit": "9d1c0e4f6a2b8c3d5e7f9a1b2c3d4e5f6a7b8c9d", "fetched_now": false, "fetched_at": null,
      "note": "no remote origin: started from the local main"}}
  ],
  "steps": [
    {"position": 0, "repository": "api", "kind": "worktree", "state": "done",
      "started_at": 1792843730810, "ended_at": 1792843731190, "duration_ms": 378},
    {"position": 1, "repository": "api", "kind": "copy", "globs": [".env", ".env.*"], "state": "done",
      "started_at": 1792843731192, "ended_at": 1792843731200, "duration_ms": 6},
    {"position": 2, "repository": null, "kind": "root_entries", "except": ["api"], "state": "done",
      "started_at": 1792843731201, "ended_at": 1792843731203, "duration_ms": 1},
    {"position": 3, "repository": "api", "kind": "run", "line": "npm install", "time_limit": 1800, "state": "failed",
      "started_at": 1792843731204, "ended_at": 1792843733904, "duration_ms": 2698,
      "failure": {"doing": "npm install (in api)", "output": "npm ERR! …"}}
  ]
}
```

`state` is `preparing`, `failed` or `ready`. `variables` are the project's as they were at
creation, not yet filled. `project_folder` is the project's folder at creation, whatever it became. A base's `fetched_now` is false when the workspace was created offline or from a local branch;
`note` is there when it started from the repository's own branch rather than the remote's, and
says why in one line (`no remote origin: started from the local main`, `origin could not be
fetched (…): started from origin/develop as last fetched`, `…: started from the local main`);
`fetched_at` (milliseconds since the Unix epoch) is when its tracking ref was last updated, `null`
when unknown. A step's `kind` is `worktree`, `copy` (`globs`), `link` (`path`), `root_entries`
(`except`: the top-level names of the project's repositories) or `run` (`line`, `time_limit` in
seconds, and `task` when it is one of the project's tasks, with `args` when the step gave values to
its parameters: the whole arguments they put after the line); its `state` is `pending`, `running`, `done`, `skipped` or
`failed`, and `failure` is there only on a failed step. `repository` is `null` for a step done in
the workspace folder. A step that ended says how long it took: `duration_ms`, from a monotonic
clock, beside `started_at` and `ended_at` (the wall clock's); a step that never ended, or ended
before durations were kept, has none. A base's `fetch` says how long reaching its remote took
(`started_at`, `duration_ms`, `outcome`: `fetched` or `failed`) and is absent when nothing was
reached (`offline`, no remote) (`docs/workspaces.md`, "How long it took").

Each method answers `not-found` when the project or the workspace does not exist;
`workspace.create`, the only one that reads the project's file, answers `invalid-config` when it
cannot be used.

#### `workspace.create`

`{"project", "name", "repositories"?, "branch"?, "bases"?, "offline"?, "ticket"?, "steps"?}`. Fetches the
base of each repository, writes the workspace, makes the worktrees and answers the workspace; the
rest of the setup goes on in the background. `repositories` is the project's default set when left
out, `branch` is `<branch prefix>/<name>` when left out (the name alone when the project's prefix is empty), and a branch that exists already is checked
out rather than started (`docs/workspaces.md`), `bases` (`{"api": "main"}`) gives a repository it takes
the branch it starts from in place of its base rule, `offline: true` fetches nothing, and `ticket` (`#123`, `123`
or a Jira key) links the workspace to a ticket (`tickets.md`); the workspace's `ticket` says it, in
every answer that shows a workspace, `null` when it has none. A branch outside the project's
branch format is `refused`, naming the pattern, unless every repository resumes it
(`docs/projects.md`, "Branch format"); so is `workspace.rename_branch` to one. `steps`, the labels
(or names) of the setup steps to run (`docs/projects.md`, "The setup"): those checked by default
when left out, none when empty, the others snapshotted `skipped`; a label the project has no step
for is `refused`, nothing made, naming its steps.

`refused`, with nothing written nor made, when the name is not one, the ticket is not one, a
repository is not the project's, a base is chosen for a repository it does not take or is not a
branch name, the branch is not one git accepts, the project has a workspace of that name, the folder
exists, the branch is checked out in a checkout of a repository (naming it), or a repository has none of its base branches, neither
on its remote nor itself. A fetch is never a requirement: a repository with no remote, whose fetch
fails, or whose remote has none of its base branches starts from the first of them it has itself,
and its base's `note` says so. A worktree that cannot be made is not a refusal: the
workspace is answered `failed`, with the step's failure.

#### `workspace.list`

`{"project"?, "cursor"?}`. `{"workspaces": [...], "more", "cursor"?}`, every workspace or the project's, by project then
name, the first that fit in one answer ("What one answer holds").

#### `workspace.show`

`{"project", "name"}`. The workspace, each repository with `changes`: `{"added", "removed",
"capped"}`, the lines added and removed in its worktree since its base commit, whether its branch
committed them or they are not committed yet, new files git does not ignore counted whole (a
binary file, a link, anything but a regular file, or a file over 8 MiB counts no line; the files a
setup `copy` step wrote and that are still as it copied them are not changes, and are left out). At most
1000 new files and 16 MiB of them are read: past that the count stops and `capped` is `true`, the
real count being higher. It writes nothing, not even git's index, but the workspace's branch when its worktrees moved to
another (`workspace.changed`, `docs/workspaces.md`, "The branch"). `changes` is `null` when git
cannot read the worktree (not made yet, or gone). `workspace.list` leaves it out: it runs no git.
Each repository also has `branch`, the branch its worktree is on (`null` when on none), `ahead`,
its commits since its base commit, and `uncommitted`, how many files `git status` shows (the links
Flottille made, the files a setup `copy` step wrote and that are still as it copied them, and the
worktrees inside it left out), each `null` when its worktree is not there.
`ready_at` is when its last preparation ended, the time of its newest `workspace.ready` event
(`docs/events.md`), kept with the workspace; `null` while it is not `ready`. `total_ms` is
the time from the request to then, `ready_at` less `created_at`, `null` as long as it is not
`ready`. `workspace.list` leaves both out. `waits_for_disk` is `true`, in both, while its removal waits for a disk
that is not mounted; absent otherwise.

#### `workspace.step_output`

`{"project", "name", "position"}`. One step of the workspace's preparation (`position` as in its
`steps`) and what it wrote, for the window to open from the project page in the run drawer:

```json
{"project": "app", "workspace": "login", "position": 3, "repository": "api", "kind": "run",
 "line": "npm install (in api)", "folder": "/work/app-work/login/api", "state": "running",
 "started_at": 1792843731200, "ended_at": null, "output": "added 212 packages", "earlier": false}
```

`line` is what the step does (the `doing` of a failure), `folder` where it does it, `state` and the
times are the step's. `output` is the last 1000 lines of what the step wrote, standard output and
error together, masked and as the program wrote it, and `earlier` says whether lines before them
were left out. It is kept as a run's output is (the last 64 KiB, cut at a line's start), read while
the step runs and kept in the store once it ended, masked before it is stored. A step that fails
without a program to speak (a `link` whose target is missing) has its reason as its output; a `run`
that wrote nothing has `it ended with exit N`. A step that never ran has none. `not-found` when the
project, the workspace or the step does not exist.

#### `workspace.forge`

`{"project", "name", "watch"?}`. The forge state of the workspace's repositories
([`forges.md`](forges.md)): the last one read when it is less than a minute old, else read now.
With `watch: true`, the connection watches the workspace: the daemon reads it again about once a
minute (less often while `gh` or `bkt` fails) for as long as the connection is open, and emits
`workspace.forge` when it changed (`docs/events.md`). A connection watches a workspace once, however
often it asks.

```json
{
  "project": "app",
  "workspace": "login",
  "branch": "app/login",
  "read_at": 1792843730808,
  "problem": null,
  "repositories": [
    {"path": "api", "branch": "app/login", "remote": "origin", "forge": "github", "repository": "acme/api", "note": null,
     "pull_request": {"number": 12, "title": "Add the login page", "state": "open", "head": "app/login",
       "base": "develop", "mergeable": true, "url": "https://github.com/acme/api/pull/12", "review": "approved",
       "checks": [{"name": "build", "state": "passing"}], "mark": "passing", "comments": 2},
     "error": null},
    {"path": "web", "branch": "app/login", "remote": "origin", "forge": null, "repository": null,
     "note": "no forge set for this repository: choose it in the project's Settings (the window), or write its `forge` in the project's file; Flottille never guesses it", "pull_request": null, "error": null}
  ]
}
```

`problem` says, with what to do, why a forge cannot be read (`gh` or `bkt` missing, not signed in;
several are joined by `; `), else `null`; the repositories it stops have no `pull_request`. For
each repository, `branch` is the one it was read for, the branch its worktree is on (`docs/workspaces.md`, "The branch"), `forge` is `github`, `bitbucket` or `null` (then `note` says why), `repository`
is `owner/name` (a Bitbucket Cloud workspace and name, or a Data Center project key and name),
`pull_request` is `null` when its branch has none, and `error` says why its forge could not be
read. A pull request's `state` is `open`, `draft`, `merged` or `closed`; `head` is its branch and `base`
the one it merges into; `mergeable` is `true`, `false` (it conflicts) or `null` while the forge does
not say; `review` `approved`,
`changes requested`, `review required` or `null`; a check's `state` `passing`, `failing`,
`pending` or `skipped`; `mark` the checks as one (`failing`, `pending`, `passing`), `null` without
checks. A Bitbucket pull request also has `reviewers`, each `{"name", "state"}` with `state`
`approved`, `changes requested` or `pending`, when it has any.

#### `workspace.ticket`

`{"project", "name"}`. The workspace's ticket, read now on its tracker ([`tickets.md`](tickets.md)):

```json
{
  "project": "app",
  "workspace": "login",
  "ticket": "#12",
  "tracker": "github",
  "repository": "acme/api",
  "title": "The login fails",
  "state": "open",
  "url": "https://github.com/acme/api/issues/12",
  "description": "Users cannot sign in.",
  "comments": [{"author": "alice", "at": "2026-10-01T10:00:00Z", "body": "I can reproduce"}],
  "older_comments": 0,
  "attachments": [],
  "read_at": 1792843730808,
  "problem": null
}
```

`ticket` is `null` for a workspace linked to none, and then nothing else but `read_at` and a null
`problem` is there. `tracker` is `github` or `jira`; `repository` is the GitHub repository the issue
is in, `null` for Jira; `state` is `open` or `closed` for GitHub and Jira's own status name for
Jira. When the ticket cannot be read (`gh` or `acli` missing, not signed in, no such ticket, a call
that failed), `problem` says why and with what to do, and the fields of the ticket are absent. All
the tracker's text is masked. `attachments` are the files of a Jira work item, `[{"name", "type",
"bytes", "author", "at"}]`, named only (Flottille never fetches one), empty for GitHub. Nothing is
kept: every call reads again.

#### `workspace.link_ticket`

`{"project", "name", "ticket"}`. Links the workspace to a ticket, or to none when `ticket` is
`null`, and answers as `workspace.ticket` does. `refused` when `ticket` is not `#123`, `123` or a
Jira key (`ABC-123`, any case). Emits `workspace.ticket` (`docs/events.md`).

#### `workspace.rename_branch`

`{"project", "name", "branch", "repository"?}`. Renames the workspace's branch to `branch` in the
repository named, or in each repository of the workspace, and answers the workspace as
`workspace.show` does without the git reads, with `"renamed": ["<repository>", ...]`
(`docs/workspaces.md`, "Renaming the branch"). All or none: it is `refused`, nothing renamed, when
the workspace is being prepared; when `branch` is not a name `git check-ref-format --branch`
accepts, is the branch a worktree is on already, exists in a repository or is checked out in a
checkout of one; when a worktree is on no branch; when a repository's branch was resumed by the
workspace, has a remote branch (the tracking ref, or what the remote lists) or has a pull request.
Each refusal says which repository and why. Emits `workspace.changed` (`docs/events.md`) when
every worktree made is on the new branch, and the record follows; renaming one repository of
several leaves the record as it is.

#### `workspace.prepare`

`{"project", "name"}`. Resumes the preparation (`docs/workspaces.md`) and answers the workspace
with `"resumed": {"redone", "retried"}`: the done steps made again because their result is gone,
and the failed or running steps tried again. A ready workspace whose results are all there is
answered as it is, both counts 0. `refused` while it is being prepared or removed.

#### `workspace.remove`

`{"project", "name", "steps"?}`. `steps`, the labels of the workspace's teardown steps to run
(`docs/projects.md`, "The teardown"): those checked by default when left out, none when empty; a
label it has no step for is `refused`, nothing touched, naming its steps. `{"removed": "<name>",
"project": "<project>", "branch": "<branch>", "branches": [{"repository", "deleted", "why"}],
"teardown": [{"label", "outcome", "output"?}]}` once its worktrees, its folder and its record are
gone: `branches` says, for each repository that still had the workspace's local branch, whether it
was deleted because its work landed and why (`"it has no commit of its own"`, `"its pull request
#12 is merged"`), or why it is kept (`"its pull request #12 is open, not merged"`, `"the forge
cannot say whether it is merged: …"`); the remote branch is never deleted (`docs/workspaces.md`,
"Removal"). While its removal, cut by a restart, waits for a disk that is not mounted, asked again it ends
the wait: the workspace is forgotten without its disk, `left` in the answer is the folder its files stay in,
and no branch is deleted. `refused`, with nothing touched, while it is being prepared or removed, while an agent
not ended or a command run works in it (each named), or when a worktree holds a
changed or untracked file or a commit on no remote, unless the forge says the branch's pull
request merged it: the message names every one, and the branch that holds the commit.
`teardown` says each step chosen, `done`, `skipped` (the workspace has none of its repositories)
or `failed` with the end of its output (a step past its time
limit is stopped and failed); a `block` step that fails refuses the removal instead, the workspace
kept and its worktrees untouched, naming the step and its output, unless the removal discards work
(`docs/workspaces.md`, "Removal"); so does what a step left in the workspace, checked again once
the steps ran.

### The follow methods

The addresses Flottille reads for the agents that follow them ([`follows.md`](follows.md)). None ever
answers a link. A `follow` parameter is the address's id or its name. An address is:

```json
{"id": "3f9a1c2b7d04", "name": "Work", "kind": "calendar", "every": 60, "made_at": 1799046000000,
 "read_at": 1799049600000, "next_at": 1799053200000,
 "failing": {"since": 1799049600000, "tried_at": 1799050500000, "why": "no-answer"},
 "who": [{"agent": "8c1d2e3f4a5b", "name": "Ada", "machine": null, "bot": true}]}
```

- `every` is in minutes; `failing` is `null` while it answers, and `why` one of the codes of
  `follows.md`, "Why one cannot be read", which is also the code of the error of `check`, `add` and
  `change`.
- `who` is who follows it now: `machine` names the other machine an agent is on, whose `agent` is
  `<id>@<its machine's key>`; `name` is a bot's name or a session's title, `null` when it is not known.

| Method | |
|---|---|
| `follow.list {}` | `{"follows": [address…]}`, by their names. |
| `follow.show {follow}` | `{"follow": address, "ahead": [item…], "news": [line…]}`. |
| `follow.check {link}` | Reads the link and keeps nothing: `{"kind", "name", "count", "next"}`, how the address names itself (or `null`), how many items are ahead and the next one (or `null`). |
| `follow.add {name, link, every?, bots?}` | Reads it, then keeps it: `{"follow": address}`. `bots`, by their ids or names, follow it. `taken` when another has the name. |
| `follow.change {follow, name?, link?, every?}` | `{"follow": address}`. A link left out or empty keeps the one it has. |
| `follow.remove {follow}` | `{"removed": address}`. |
| `follow.read {follow}` | Reads it now: `{"outcome", "follow": address}`, `outcome` `nothing`, `changed` (with `changes`) or `failed` (with `why` and `says`). |
| `follow.allow {follow, bot}` | The bot follows it, of any machine: `{"follow": address}`. |
| `follow.stop {follow, bot}` | It follows it no more; `bot` is also the `agent` of one of `who`. |

An `item` is `{"item", "title", "when": {"start", "end", "day"}, "facts": [{"name", "value"}]}`, `when` in
milliseconds, its `end` excluded; with `day`, the midnights of its dates in UTC, a date on every clock.

A line of `news`, the last first, 50 at most, has `at` and its `kind`:

- `changed`: `changes`, 20 at most, `more` the others, and `told`: each who follows it, as in `who`, with
  `told` (`false` while it waits to be), `read_at`, when it read it, and `turn`, what it did then, as
  `bot.past` has it; an agent of another machine has neither, its machine alone knowing them. A change is
  `{"what", "item", "title", "when", "was", "details": [{"name", "was", "now"}], "at"}`: `what` is `new`, `moved`, `changed`, `cancelled` or
  `back`; `was` its former time when it moved; a detail too long to be told has both sides `null`.
- `quiet`: `count` reads that found nothing, one after the other, since `since`.
- `lost`: it answered no more, `why`; `back`: it answers again.

### The items methods

Every pull request and ticket of a project, as the daemon last read them ([`items.md`](items.md)).
An item is `{project, kind, source, repository, key, title, state, author, assignees, labels, url,
updated_at, seen_at, mine, details, checks: [{name, state, started_at, ended_at, link, outcome}]}`; a
source is `{kind, target, source, cursor, round_at, failures, problem, note}`, `note` saying what
its last round could not read (a list cut at its cap, `mine` unknown). `not-found` when there is
no such project.

#### `items.list`

`{"project", "kind"?, "state"?, "repository"?, "mine"?, "author"?, "merged_since"?,
"merged_until"?}`: `author` keeps those of one author, as its source names them, whatever the case;
`merged_since` and `merged_until` (milliseconds, the end excluded) the pull requests merged then;
`kind` is `pull` or `ticket`, `state`
one of an item's states (`open`, `draft`, `merged`, `closed`), `repository` a path of the
project's (a Jira work item has none), `mine` true for the user's own. Answers `{project, items,
sources}`, the items most recently changed first, from the store: nothing is read. Each source
has its `mine_unknown`: why its last round could not tell which items are the user's, `null`
when it could.

#### `items.show`

`{"project", "kind", "id", "repository"?}`: the stored item whose key is `id` (`12`, `#12`,
`ABC-1`); `not-found` when none is stored, `refused` when several repositories have one and
`repository` does not say which.

#### `items.followed`

`{"project"}`: what the bots follow of the project, among what is open there, from the store: nothing
is read.

```json
{"project": "app",
 "open": {"pull": {"count": 12, "at_least": false}, "ticket": {"count": 1000, "at_least": true}},
 "followed": [{"kind": "ticket", "repository": "api", "key": "263", "title": "Export the week",
   "state": "open", "url": "https://github.com/acme/api/issues/263",
   "updated_at": "2026-11-01T04:23:00Z", "by": ["3f9a1c2b7d04"]}]}
```

- `count` is how many are open, drafts included; `at_least` when there may be more, as a list of a
  source was cut at its cap once, or a source was not read whole yet (`docs/items.md`). `null` while no
  source of that kind was.
- `followed` is each pull request and ticket a bot subscribed to, once, the last that moved first; `by`
  is the bots, by their ids (`<bot>@<machine>` for one of another machine). `title`, `state`, `url` and
  `updated_at` are `null` for one no round read yet.

#### `items.refresh`

`{"project"}`: a round of every source of the project now, whatever its rhythm, after the one
running when there is one; answers `{project, sources}` once it ended.

### The command methods

A project's commands (`docs/commands.md`). A command in a result is `{"name", "description"}`,
and `"path"` when it points at a file (relative to the project folder); `command.show` and the
edits add `instructions`, those of a command that points at a file read from it now, or `"problem"`
(the file and why) when they cannot be read. A command grants nothing: it is a message, sent
as `/name` with `agent.start`, `agent.run` or `agent.send`, and each call the session makes goes
through the gate's classes and the session's mode. `not-found` for a project or a command that
does not exist, `refused` for an empty description or instructions (or instructions given to a
command that points at a file), `invalid-config` when the
project's file cannot be used. The `procedure.*` methods of earlier versions, the runs with them,
are gone.

#### `command.list`

`{"project"}`: `{"project", "commands": [...]}`, by name.

#### `command.show`

`{"project", "name"}`: the command.

#### `command.add`

`{"project", "name", "description", "instructions"}`, or `{"project", "template", "name"?}` for one
of Flottille's templates as it is (`open-prs`, `merge-stack`, `close`; `name` the template's when
left out, and nothing else given). Writes `[commands.<name>]` in the project's file, what is
around it kept, and answers the command. `refused` when the project has one of that name,
`not-found` for a template Flottille has not.

#### `command.edit`

`{"project", "name", "description"?, "instructions"?}`: what is given replaces what the command
had. Answers the command.

#### `command.detect`

`{"project"}`: what the project folder's `.claude/commands` holds, in the shape of `skill.detect`
(`"folder": ".claude/commands"`, each `.md` file named after the file, its `description` the front
matter's or the first line of its text).

#### `command.import`

`{"project", "names"?}`: as `skill.import`, into `[commands.<name>]` with `path`, answering
`{"project", "imported": [command...], "skipped": [...]}`.

#### `command.remove`

`{"project", "name"}`: `{"project", "removed": "<name>"}`.

### The task methods

A project's tasks (`docs/projects.md`, "Tasks"), as its Settings edit them. A task in a result is
`{"name", "line", "repository", "serve", "check", "read_only", "ask_before_running", "ready",
"down", "url", "needs", "params"}`, `repository` `null` for the place's top, `needs` the services it needs (none: `[]`), `params` its parameters as the file declares them (none: `[]`, `docs/projects.md`, "Parameters"), `ready` `null` or `{"line"}`, `{"url"}` or
`{"command"}`, `down` `null` or `{"line"}` (kept by an edit that does not give it, dropped with `ready`), `url` `null`, an address or `{"command"}` (`docs/projects.md`, "Tasks"). Each write is checked as the file is, and written under
`[tasks.<name>]` where it stands, what is around it kept, a flag that is off left out.
`not-found` for a project or a task that does not exist, `refused` for a task the file would
refuse, `invalid-config` when the project's file cannot be used.

#### `task.list`

`{"project"}`: `{"project", "tasks": [...]}`, by name.

#### `task.show`

`{"project", "name"}`: the task.

#### `task.add`

`{"project", "name", "line", "repository"?, "serve"?, "check"?, "read_only"?,
"ask_before_running"?, "restart_after_stop"?, "ready"?, "down"?, "url"?, "needs"?, "params"?, "then"?}`: the task. `refused` when the project has one of that
name, `needs` names a service `services.toml` does not hold, or `then.restart` names a task that
is not a served task of the project (`{"restart": ["api:dev"]}`, `docs/projects.md`, "Tasks").

#### `task.edit`

`{"project", "name", "line"?, "repository"?, "serve"?, "check"?, "read_only"?,
"ask_before_running"?, "restart_after_stop"?, "ready"?, "down"?, "url"?, "needs"?, "params"?, "then"?}`: what is given replaces what the task had
(`params` the whole list, `[]` removing them; `then` `null` or `""` removing it; `serve: false` is
`refused` while another task restarts it)
(`repository: null` puts it back at the top; `ready`, `down` or `url` `null` or `""` removes it, and removing `ready` removes `down`). Answers
the task.

#### `task.copy`

`{"project", "name", "to"}`: writes the task in the project `to`, as `task.add` writes it (same
name, line and flags), and answers it with `"project"` the target. Its `repository` is kept when
`to` has a repository of that path, else it runs at the top of the place. `refused` when `to` has
a task of that name, when `to` is `project`, or while `to` is being removed; `not-found` for a
project or a task that does not exist.

#### `task.remove`

`{"project", "name"}`: `{"project", "removed": "<name>"}`. `refused` while a setup step runs it,
or another task restarts it (`then.restart`).

#### `task.run`

`{"project", "name", "workspace"?, "params"?}`: `{"project", "name", "run"}`, at once. `params`
gives the values of the task's parameters by name (`docs/projects.md`, "Parameters"): a value
outside its bounds, an unknown or a missing required one, or any on a task with none, is
`refused` naming the parameter and its bounds, before anything starts; `run.restart` gives the
same values again. The user runs the task
in the project folder with the project's variables, or with `workspace` in that workspace with its
own (a session's rail runs it in the session's workspace), as a run of no agent: no gate, no
delivery (`docs/tools.md`, "Tasks and runs"). A task that keeps running (`serve`) and already runs
for the user in the same place is joined: its run is answered. `refused` when the project has no
such workspace. It is followed with the run methods. The services the task
needs are started first and waited for (`docs/projects.md`, "Services"): `refused` naming the
service that failed, or was not ready in time, and why.

### The service methods

The services of the machine (`docs/projects.md`, "Services"), kept in `services.toml`. A service in
a result:

```json
{
  "name": "auth",
  "folder": "/home/me/work/auth-api",
  "line": "npm run start:dev",
  "needs": ["mongo"],
  "ready": {"url": "{url}"},
  "url": "http://localhost:3001",
  "ask_before_running": false,
  "state": "ready",
  "why": null,
  "run": "5d2c0f1a9b3e",
  "address": "http://localhost:3001",
  "needs_stopped": [],
  "needed_by": [{"project": "app", "tasks": ["api", "web"], "running": ["api"]}],
  "needed_now": ["app's api"]
}
```

`folder` is where it runs, absolute (the home when the file names none); `ready` and `url` are
as the file says them. `state` is `stopped`, `starting`, `ready`, `running` (it says no ready),
`outside` (it answered before Flottille started it) or `failed`, `why` then the line that says why.
`run` is its run, going on or the last one, read with the run methods' `run.output` too; a
service's run has an empty `project` and is not listed by `run.list`. `address` is its run's
address, or the file's. `needs_stopped` lists what it needs that does not run. `needed_by` lists
the projects whose tasks need it, directly or through another service's `needs`, each with those
tasks and, in `running`, those of them that run now. `needed_now` says what runs now and needs it:
each running task's (`app's api`) and each other service that runs and needs it, directly or not
(`the service file`). `not-found` for a
service the file does not hold, `invalid-config` when the file cannot be used, `refused` for a
write the file would refuse (nothing is written).

#### `service.list`

`{}`: `{"services": [...]}`, by name.

#### `service.show`

`{"name"}`: the service.

#### `service.add`

`{"name", "line", "folder"?, "needs"?, "ready"?, "url"?, "ask_before_running"?}`: the service,
written under `[services.<name>]`, what is around it kept. `refused` when there is one of that
name. Emits `service.changed`.

#### `service.edit`

`{"name", "line"?, "folder"?, "needs"?, "ready"?, "url"?, "ask_before_running"?}`: what is given
replaces what the service had (`folder`, `ready` or `url` `null` or `""` removes it). Answers the
service. Emits `service.changed`.

#### `service.remove`

`{"name"}`: `{"removed": "<name>"}`. `refused` while another service or a project's task needs
it, naming them. Emits `service.changed`.

#### `service.start`

`{"name"}`: `{"service": {...}, "started": [names]}`, once it started: what it needs first, each
waited for until it is ready, then the service itself, not waited for. A service that runs is not
started again (`started` is empty), nor one that answers already (its state is then `outside`).
`refused` naming the service that failed and why. Emits `service.started` for each it starts.

#### `service.stop`

`{"name", "force"?}`: `{"service": {...}}`, once it ended: its whole process group, as `run.stop`
does. What it needs and what needs it go on. `needed` while something running needs it (its
`needed_now`) and `force` is not `true`, with the sentence that says what goes on without it
(`Stop auth? app's api needs it and is running: it goes on without it.`) and, in the error's
`data`, `{"needed_by": ["app's api"]}`, what runs and needs it, as `needed_now` says each, for a
client to draw: nothing is stopped.
`refused` when it is not running, or runs outside Flottille, which does not stop it. The agent of
each run that needs it is told it was stopped (`docs/tools.md`, "Tasks and runs").

#### `service.output`

`{"name", "tail"?}`: `{"service", "run", "output", "earlier"}`, the last `tail` lines (200 by
default, 1 to 1000) of what its run wrote, masked, `earlier` whether lines before them were left
out; `run` and an empty `output` when it never ran.

### The setup methods

A project's setup (`docs/projects.md`, "The setup"): the steps that prepare each new workspace,
as `[[setup]]` tables, in order. A step in a result is the step's keys as the file has them, and
`number`, its place from 1. Each write is checked as the file is, and the tables are edited
where they stand: a step keeps the comments above it, and moves with them. Each answers
`{"project", "steps": [...]}`, the whole setup after it. `not-found` for a project or a number it
does not have, `refused` for a step the file would refuse, `invalid-config` when the file's setup
is not `[[setup]]` tables. A setup step may hold `label` and `checked` (`docs/projects.md`, "The
setup"); a label is no other step's name. Each listed step says `checked` and its `name`, its
label or, without one, its kind, target and repository (`copy .env`, `run make in api`, a second
alike numbered), what a creation names it by.

Each method but `setup.list` takes `"teardown": true` to change the teardown instead, the
`[[teardown]]` steps run when a workspace is removed (`docs/projects.md`, "The teardown"): a step
is then `{label, checked?, run | task, repository? | for_each_repository?, time_limit?,
on_failure?}`, its label one no other step has. Every answer is the list, `{project, steps,
teardown}`, each teardown step with its `number`, `checked` and `on_failure` said.

#### `setup.list`

`{"project"}`.

#### `setup.add`

`{"project", "step", "at"?, "teardown"?}`: `at` the number it takes, the last when left out.

#### `setup.edit`

`{"project", "number", "step", "teardown"?}`: the step replaced, whole.

#### `setup.remove`

`{"project", "number", "teardown"?}`.

#### `setup.move`

`{"project", "number", "to", "teardown"?}`: the step takes number `to`, the others between moving
by one.

### The agent methods

An agent is one agent session run over ACP (`docs/agents.md`), named by an opaque id. None of
these methods waits on the agent: what it does comes as events (`docs/events.md`), and `after`,
in the answers that start something, is the number to give `events.watch` to follow it from
there. An agent in a result:

```json
{
  "id": "3f9a1c0b7d2e",
  "provider": "claude",
  "role": "lead",
  "parent": null,
  "depth": 0,
  "epoch": 0,
  "title": null,
  "brief": null,
  "launched_by": null,
  "led": false,
  "led_by": null,
  "bot": null,
  "detached_from": null,
  "routine": null,
  "reported_at": null,
  "quiet_turns": 0,
  "waiting_on_answer": false,
  "gate_mode": "auto",
  "pinned": false,
  "account": "Default",
  "project": "app",
  "workspace": "login",
  "folder": "/work/app-work/login",
  "state": "idle",
  "state_reason": null,
  "created_at": 1792843730808,
  "updated_at": 1792843741200,
  "active_at": 1792843741190,
  "ended_at": null,
  "chosen": {"model": "sonnet", "effort": "high", "mode": null},
  "taken": {"model": "sonnet", "effort": "high", "mode": null},
  "native_id": "0f6c…",
  "agent_version": "flottille-claude-bridge 0.1.0",
  "reopens": true,
  "images": true,
  "instructions": "…\n\n__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__\n\n…",
  "tools": ["mcp__flottille__fs_read", "…"]
}
```

`workspace` is `null` for the project folder itself. `state` is `starting` (its process starts
and its session opens), `working` (a turn runs), `idle` (between turns, its process running or
released; its `state_reason` says why its last turn failed when that left its session usable,
`docs/agents.md`, "A failed turn"), or one of the final states: `ended`, `failed` (`state_reason`
says why). A final state is never left, but for an ended or failed root the user resumes
(`agent.resume`).
`provider` is the provider it runs on, until the user gives it another (`agent.account`; `docs/agents.md`, "Providers"); `account` the
account it runs on, by its name (`docs/agents.md`, "Accounts"; `null` for an agent of before, which
runs on the first one). `other_accounts`, when there is one, names those of its tree with the other providers. `chosen` is what
was asked, or the project's default model, `null` for the agent's default; `taken` what the agent reported
at the last start of its process; `reopens` whether its agent offered to resume or load a session
when it last opened one, `false` once Flottille forgot an ended root's session; `images` whether
it took images in a prompt when it last started, `null` before it did. `active_at` is its last sign of activity, `null` before the
first. `exchanged_at` is its last exchange: the later of the last message the user gave it (the
moment a prompt took it) and the end of its last turn, `null` before either; unlike `active_at`,
what the agent does during a turn never moves it, which is what a list of sessions sorts by. `instructions` are frozen when the agent is created, `tools` are its role's and change with
it (`docs/tools.md`, "When the tools change"); `tools_outdated` says whether its running session
runs an older list than that. `parent` is the agent that
launched it (`null` for a root), `depth` its depth in the tree, `epoch` the number of its session
(each replacement adds one), `title` and `brief` a child's task, or for a root the title its
agent or the user named its session with (`docs/tools.md`, "The session's title"), `titled_by`
who did (`agent` or `user`; `null` for a child and a session not named yet, which keeps the first
line of its first message), `shown_title` (in `agent.show`, `agent.list` and the tree, #2502) the
title every client shows a session with, decided by the daemon alone (`docs/tools.md`, "The
session's title"): `""` while nothing says its work, each client then naming it in its own words;
left out for a child, whose title is its `title`, and by a daemon of before, `launched_by` the id of the agent
that started a root for the user (`null` for a root the user started, and for a child), whose
`brief` is then that agent's first message, never the user's, `led` whether that agent leads it
(`led_by` its id, `null` for a session handed to the user, `docs/tools.md`, "Sessions an agent
starts"), `bot` the id of the bot that leads it, on the bot's own machine, whether the bot runs
here or on another machine (`null` for any other session; a window counts it on the bot's row and
marks nothing on the session's, `docs/bots.md`, "The sessions it launches"), `detached_from` the agent the user detached it from (`agent.detach`; `launched_by` is
then `null`), `routine` the routine whose run it is, by its id, while it is the routine's: no
client makes a row of it among the user's sessions but while it needs the user; `null` for any
other session, and for a run the user wrote to, which is theirs from then on (`agent.claimed`,
`docs/design.md`, "Routines"), `launched_from` (in `agent.show`, `agent.list` and the tree) the agent of another
machine that started it here, `{"machine", "agent", "kind", "session"}` (`session` the root of
that agent's tree there, whose Agents panel holds it), `null` for any other: with `kind`
`child` it is that agent's child, at its depth plus one, its `parent` that agent stood in for here
(`<agent>@<machine's key>`), and only that agent writes to it (`docs/remote.md`, "A tree across machines"), `reported_at` when it reported,
`quiet_turns` its turns ended without a report in a row, `waiting_on_answer` whether a question of
it waits for an answer: a child's from its parent, a led session's from its pilot, any other
root's from the user, until that one writes to
it (`docs/agents.md`, "The tree"). `gate_mode` is its session's mode, `ask`, `auto` or `full`
(`agent.mode`). `pinned` whether the user pinned the session, which the inactivity ending then
never ends (`agent.pin`, `docs/design.md` §5.7); `false` for a child. `subject` (in `agent.list` and the tree) is what the session is about, derived
from what it took in hand (`docs/design.md` §10, "What a session is about") and kept as its last
`agent.updated` said it, so that a list derives nothing: `null` while it
never held anything, else `{"kind", "key", "title", "url", "from", "last", "pull_request"}`, `kind`
being `ticket`, `pull_request` or `free`; `key` the ticket's (`#5`, `ABC-12`) or the pull
request's (`#12`), `null` when free; `title` as the items last read it, `null` when unknown or
free; `url` a ticket's page on its tracker as the items last read it, `null` when unknown (a subject kept before `url` was said gets it from the items when it is read, so a client always has what its Open button opens; a pull request's is `pull_request.url`); `from` where it comes from in a few words (`the workspace's linked ticket`, `a ticket it
changed`, `a ticket it subscribed to`, `a ticket it read`, `a pull request it opened`, `what it
last held`); `last`, only when free, what it last held (`#5 done · #12 merged`); `pull_request`
the pull request it opened or its branch's, from the items the daemon keeps (`details.head`),
`{"key", "repository", "title", "state", "url", "checks"}`, `checks` one mark (`passing`,
`failing`, `pending`) or `null`, never read from the forge for this; `null` when there is none.
A change of it is an `agent.updated` event (`docs/events.md`). An ended session keeps the subject
it had when it ended. `run` (in `agent.list` and the tree) is the last run its tree followed
(`forge` `run` or `follow_run`, `docs/forges.md`, "Following a run") that ended, as the round that
ended the following read it, or `follow_run` when it found it over already, never read from the
forge for this: `null` while none ended, else
`{"run", "forge", "project", "repository", "result", "link"}`, `result` how it ended in the
forge's word lowercased (`failure`, `timed out`, `successful`); kept on the session's root, the
next one that ends taking its place, and told as an `agent.updated`. A pilot counts it as a red
check when it ended red (`flottille_core::leads::run_ended_red`: neither a success, a skip nor a stop).

Each method answers `not-found` when the agent does not exist.

#### `agent.start`

`{"project", "workspace"?, "provider"?, "account"?, "model"?, "effort"?, "mode"?, "gate_mode"?, "role"?, "message", "images"?, "texts"?, "files"?}`.
`account` is one of its provider's, by the name it is shown by or its first one, the active one when left
out: `refused` when it is not there, is signed out or is at its usage limit (`docs/agents.md`, "The account
of a launch"). Creates a root agent in the project folder or the workspace, and gives it its first message:
`{"agent", "after"}`. `gate_mode` is the session's mode (`ask`, `auto` or `full`, `docs/design.md`
§7.1), the default mode of new sessions when left out (Auto unless set, `provider.set_new_session_mode`):
it is the root's before its first message is given, so that the first turn's calls already
follow it. Only the user's door names it: `agent.start` is answered on the user's socket alone (a
client an agent started is refused), and no tool of an agent, nor the pilot door's `agent_start`,
takes a mode; the pilot door starts its session in `auto`, whatever the default. `invalid-params` for another mode, and nothing is
started. `images` is as in `agent.send`, and goes with the first message; with
images, the message may be empty (pictures alone are a first message). They are judged and stored
before the agent exists, so that one refused, or one that cannot be stored, starts none, and a
session replaced is given them again with its first message. A provider whose last agent that
started said it takes no images (`images: false` in `provider.list`) is refused them (`refused`,
"the agent of `<provider>` takes no images"); while none of its agents has said, they go with the
message, and an agent that takes none says so in the text it keeps ("`[n images not sent: this
agent takes no images]`"). `role` is `lead` (the default) or `worker`. `provider` is the project's, else the first
one enabled, when left out; `model` the project's when the provider is the project's, else the
provider's default; `model` and `effort` are values of the session's options, as the provider
lists them (`provider.list`). `not-found` when the project or the workspace does not exist;
`refused` when the workspace is not ready, the message is empty, the role is not one (the sentence
lists them), a `mode` is given (Flottille's gate decides every tool call, and a permission mode of
the agent's could only loosen it), the provider does not exist, is not enabled or not ready (the
sentence says why, and names the ready ones), or the provider's models are known and the model or
the effort is not among them (the sentence names those it offers). While they are not known yet,
a model or an effort the agent does not offer is known only once its session is open: the agent
then fails (`agent.failed`), saying what it offers.
`agent.run` is the name this method had before the pilot door: it is still answered, the same.
A message `/name rest`, where name is one of the project's commands, is sent as that command
(`docs/commands.md`, "Sending one"), here and in `agent.send`.

#### `agent.send`

`{"agent", "message", "images"?, "texts"?, "files"?, "compact"?, "quotes"?, "delivery"?, "seen"?}`. Gives the agent a message (a `user` delivery), played after the turn that
runs if one does, starting its process again when it was released: `{"agent", "after",
"delivery"}`. `delivery` is the id of the delivery stored for the message: its `delivery.queued`
event (numbered after `after`), then `delivery.sent` when a prompt takes it (`docs/events.md`), name
it, so that a client follows the turn of its own message even when another client writes to the
agent at the same time.
`refused` when the agent is in a final state, the message is empty, or the agent is a child: only
its parent writes to it, and the sentence names its root. A question it asks its parent the user
answers with `agent.answer` (#1537).

`quotes` are the passages of the conversation the user quoted to answer them (#1933), each
`{"text", "answer"?, "from"?}`: the passage, an answer (an older window's), and where it was
written, `{"agent", "seq"}` (the agent whose conversation holds it and the number of the event that
made its row). A quote stands in `message` where the user put it, as a picture does: the marker
`[Quote <n>]` (#2122), `n` its place in `quotes` from 1; the first marker of a number is its place,
another copy or a number past the list stays text. The agent reads the message in the order it was
written, each marker the passage as a block quote (each line after `> `) on lines of its own,
followed by a blank line so that what comes after is never read as part of the quote
(`I agree with [Quote 1] but not` reads `I agree with\n> passage\n\nbut not`), its answer after it
when it has one. A `[Quote <n>]` the user typed by hand is sent with a word joiner after its `[`,
which the agent does not see: it stays words, as a pasted text's marker does. A quote whose marker is not in the message (an older window's) comes before the
text, followed by its answer, a blank line between each (`> q1\n\na1\n\ntext`), as it always
did: an older daemon given a new window's message reads its quotes so, then the text with its
`[Quote 1]` words. `from` is never in the prompt, nor anything else of the window. The delivery keeps
the quotes and the user's own text beside what the agent read (`typed` of `agent.prompted`), and the
window draws each placed quote as a chip where it stood, a click on it showing where it was written
(an unplaced one as a block quote above the text). `refused` for more than 20 quotes, an empty
passage, a passage or an answer over 64
KiB, or a `from` with no agent; `invalid-params` for another field.

`delivery` is the id the client chooses for its delivery, `user-` and 1 to 64 hexadecimal digits
(`invalid-params` otherwise): the answer and the events name it, and a message sent again with the
same id is stored once. A command of an extension typed as the message (`/review`) is run once by
that id too: sent again, it answers as a message does, unless it was refused the first time. The window names each message it sends, so that one written to a machine
that is off, which waits on the window's machine and is answered `{"waits": "<machine> is offline
since 22:14"}` (`docs/remote.md`, "Machines are one"), is known when its record comes (#2043).
`bot.send` takes it too.

`seen` is the asks (the numbers of their `agent.asked` events) whose card was in front of the user as
they sent the message: it answers those once the agent took it, and leaves every other open
(`docs/tools.md`, "Answering an ask"). Left out, what was in front is not known: it answers none by itself, and the agent says whether it
does. A number that is no open ask of the
agent to the user is nothing, and `bot.send` takes the list and answers none. A machine of before it
refuses the field: the window sends the message again without it.

`compact` is the composer's **Compact** chip (compact before sending): when the agent's prompt cache expired
(`agent.cache_expired`), `true` compacts it before the turn the message starts and `false` sends it
to the session as it is, whatever the setting `after_expiry`; left out, the setting decides.

`images` is a list of `{"mime", "data"}`, `data` the image's bytes in base64: a pasted or dropped
picture, sent as ACP image blocks where the message puts them. The message marks a picture by
`[Image N: <name>]`, `N` counted from 1 in the message: the prompt is the text up to the marker of
the first image, that image's block, the text up to the next marker, and so on (the k-th image
goes after the first marker numbered k; another marker of that number, or one whose number names
no image, is text). An image without a marker is marked after the text, `[Image N: <file name>]`,
and its block goes there: the stored message keeps the text as it was sent, and the
`agent.prompted` event the text with every marker, its images in that order. With images, the
message may be empty. `mime` is `image/png`, `image/jpeg`, `image/gif` or `image/webp`; a message carries 20
images at most, 5 MiB each (20 is the least of what the providers document: the Claude API takes
100 or more images per request, the OpenAI API 1500, and OpenCode leaves the count to its
provider; the Claude API also asks every image of a request of more than 20 to be 2000 px at most
on its long side). A PNG or a JPEG whose long side is over 2000 px is scaled down to 2000 px
before it is written, keeping its proportions and its format; a GIF and a WebP (they may be
animated) are kept as they came, and so is a file that cannot be read as the picture its `mime`
says. The daemon writes them in `$XDG_DATA_HOME/flottille/images/<agent>/`
(never the project's), and the `agent.prompted` event of the turn that sends them names them.
`refused` for an image of another type, bad base64, an empty or too big image, too many, and
when the agent's agent said, when it last started, that it takes no images (`images` of the
agent, below); before it started once, `images` is `null` and the message is accepted: if the
agent turns out to take no images, none is sent and the text of the turn ends with
`[N images not sent: this agent takes no images]`. A file gone when the turn starts leaves
`[image <name> is missing]` in the text. Merged queued messages make one prompt of 20 images and
10 MiB at most (the first message is always whole); the others wait for the next turn. The
images of an agent go with it: when it ends for good, or 7 days after a root that can be resumed.

`texts` is a list of `{"name", "text"}`: a long text pasted in the window's composer (more than
4,000 characters or more than 80 lines), attached as a file instead of filling the message. The
message marks each one by `[Pasted text N: <name>]`, `N` counted from 1 in the message (the k-th
text takes the first marker numbered k; a text without one is marked after the text). The daemon
masks the text as it masks every delivered text, writes it whole, never cut, as
`<stamp>-text-<n>.txt` in the agent's folder beside its images, and says in the message, in the
marker's place, where the agent reads it with its own read tool: `[Pasted text N: pasted-text.txt
· <bytes> bytes · read it at <path>]` (the `delivery` and the `agent.prompted` event keep the
message so). The name it says is always the daemon's, `pasted-text.txt`, whatever `name` holds.
A message carries 20 texts at most, 5 MiB each (`refused` for more, an empty text, or one too
big); a text with no marker is marked after the message; with texts, the message may be empty. The
files go with the images of the agent. `agent.start` takes `texts` as it takes `images`.

`files` is a list of `{"name", "data"}`: any other file the user attached (#2132), `data` its bytes
in base64. The message marks each one by `[File N: <name>]`, `N` counted from 1 among its files. The
daemon writes it as `<stamp>-file-<n>.<ext>` in the agent's folder beside its images, for the user
alone and never executable, `<ext>` the name's extension when it is 1 to 10 letters or digits, and
says in the marker's place what the agent reads of it with its own read tool, which the gate lets
through:

- a file that is text (plain text, Markdown, CSV, JSON, source), masked as every delivered text is:
  `[File N: <name> · <bytes> bytes · read it at <path>]`. UTF-16 with a byte order mark, and
  Windows-1252 for a file named as a text (`.csv`, `.txt`, `.log`...), are written as UTF-8;
- an office document (Word, Excel, PowerPoint) or a PDF whose text could be extracted (at most 2 MiB
  of it, masked, in 20 s for the whole message), which is written beside it as `<file>.txt`:
  `[File N: <name> · <bytes> bytes · its text was extracted, read it at <path>.txt]`, a PDF with
  its pages first (`· 12 pages ·`), or how many hold no text (`· 30 of 32 pages have no text ·`: a
  letter with scanned annexes), each said at its place in the text (`[page 3 has no text]`). A text
  cut at 2 MiB ends between two words. The text is all an agent gets of it, never the PDF;
- any other: `[File N: <name> · <bytes> bytes · no text could be extracted from it, the file is at
  <path>]`, with why when it is known (`from it (it is behind a password), the file`).

An office document and a PDF are parsed by a process of its own, the page reader of `web`
(`docs/tools.md`), which opens no file and no socket, has 512 MiB of memory, and is killed at the
deadline: 64 MiB inflated, 2,000 parts at most. What it cannot read is a file with no text.

A PDF with pages and no text, a scan, is shown to an agent whose `initialize` says it takes a PDF
(`docs/agents.md`, "PDFs"): a document block right after its marker, once, in the prompt that brings
the user's message for the first time (again when that turn fails, which gives the message back),
never when a message is given again (a compaction, a session
that replaces another). One session of the agent's program is shown 20 pages and 5 MiB of scans at
most, since each stays in its conversation. The marker says what became of it: `(a scan, its pages
follow)`, or why it is not shown (`(a scan, not shown: this agent takes no PDF)`). The markers with no file yet take the
files in the order of their numbers; one that has its file already (a message taken back with
`agent.unqueue` and sent again) keeps it; a file with no marker is marked after the message, and a
copy of a marker is text. A message carries 20 files at most, 20 MiB each and 50 MiB together
(`refused` for more, an empty file or bad base64); its name is said without the characters that hide
or turn a text; with files, the message may be empty. The files go
with the images of the agent. `agent.start` takes `files` as it takes `images`.

`upload` names the upload of `agent.upload` whose files are the message's pictures, pasted
texts and files, in their numbers' order, as if it carried them inline (`docs/remote.md`, "Pictures sent to
another machine"): the upload is gone once the message took it. `not-found` when the sender has no
such upload (dropped 2 minutes after its last chunk, or another device's); `refused` when a file
of it arrived in part (the upload stays, for the rest), or when the message carries `images`,
`texts` or `files` too. `agent.start` takes `upload` as it takes `images`.

#### `agent.upload`

`{"upload", "file", "kind", "mime"?, "name"?, "size", "offset", "data"}`. One chunk of a picture, a
pasted text or a file of a message to come, which names the upload in `agent.send` or `agent.start`: `{"upload",
"file", "received"}`, `received` the bytes of that file kept so far. `upload` is the sender's name
for it, 1 to 64 letters, digits, `_` or `-`; `file` the picture's number among the message's
pictures (`kind` `image`, with its `mime`, as `agent.send` takes it) or the text's among its texts
(`kind` `text`, UTF-8, no `mime`) or the file's among its files (`kind` `file`, with its `name`, no
`mime`), from 1; `size` the whole file's bytes; `data` the chunk in base64,
512 KiB at most, starting at `offset`, which is where the chunks before it ended. The bounds of a
local message hold at each chunk, before any of it is kept: `refused` for a number past 20, a type
not taken, a size of 0 or over 5 MiB (20 MiB for a file, 50 MiB for a message's files together), a chunk too big, empty or not base64, one out of order, a
file whose size, type or name changed, one longer than its size, and a sender with 2 uploads waiting
already (the machine holds 8, `busy:` past them); each refusal says which picture, text or file. An
upload is its sender's (the device that signed it, or this machine's clients), kept in the
daemon's data folder under names of its own, and dropped 2 minutes after its last chunk unless a
message took it.

#### `agent.answer`

`{"agent", "question", "answers"}`. The user's answers to an ask of the root (`docs/tools.md`,
"ask"): `question` is the number of its `agent.asked` event (`questions` of `agent.tree`), and
`answers` one per question, in order, each `{"choices"?, "text"?}`: the labels of the options
chosen (one at most when the question is not `multiple`) and the user's own words (several lines
allowed), at least one of the two. The daemon sends the root one message (a `user` delivery, as
`agent.send` does, its id `answer-<question>-…`) that quotes each question and gives its answer
under it (the options chosen on one line, the words after); a single question without options is
answered by the words alone, as a message always answered it. It answers that ask alone: the
root's other asks still wait. The answers are kept with the ask (`agent.answered`, `asked` and
`answers`), and the window shows them as the ask's card, folded to them, where a message of the user
would be. It
answers as `agent.send`: `{"agent", "after", "delivery"}`. `refused` when the ask does not wait for
the user's answer (answered, replaced, never asked of the user), when an answer to it waits or was
taken already (one withdrawn with `agent.unqueue` does not count, the ask may be answered again), when
the answers do not fit its questions (`1 answers for 3 questions: answer each`, `question 2 has no
answer`, `question 1 has no option Maybe`, `question 1 takes one option`), for a child that waits
on no answer, or for an agent in a final state. A child's ask to its parent, while it waits
(`launcher_questions` of `agent.tree`), is answered the same way (#1537).

#### `agent.unqueue`

`{"agent", "delivery", "images"?}`. Takes back a message the user wrote to a root that still waits
for the root to read it (`queued` of `agent.tree`): `{"agent", "delivery", "text", "images", "quotes"?}`. The
root never reads it, and `delivery.withdrawn` is its event (`docs/events.md`). `text` is the
message as it is stored (masked), as the user typed it for one that used commands or quoted
passages, whose quotes are `quotes` (as `agent.send` took them, masked); `images` are its pictures, `{"mime", "data"}` as `agent.send`
takes them, when the request says `"images": true`, else empty (the picture files are deleted
either way). The check and the withdrawal are one transaction: `refused` with "already read by
the agent" when the root took the message first (nothing changes), "that message was withdrawn
already", or for a child; `not-found` when no such message waits for the agent. Only the user's
messages (`kind` `user`) can be taken back. A question the message had answered, before a turn that
failed gave it back, waits again (`waiting_on_answer`, `questions`, its notification).

#### `agent.send_now`

`{"agent", "delivery"}`. Hands the root a message that waits, at once: `{"agent", "delivery"}`.
The message becomes a `redirect` (`docs/agents.md`, "Deliveries"): the turn that runs is cancelled
(an ACP cancel, the process lives), and the next prompt is this message alone, ahead of the other
waiting messages, which stay queued in their order. Refused and not found as `agent.unqueue` is.

#### `agent.image`

`{"agent", "name"}`. An image of the agent's, by a name `agent.prompted` gave: `{"mime", "data"}`.
`not-found` when there is none. A pasted text of the agent's (`agent.send`, `texts`) is given the
same way, by the file name its marker ends in: `{"mime": "text/plain", "data"}`.

#### `agent.forget_file`

`{"agent", "name"}` → `{"agent", "name"}`. Deletes a file attached to a message taken back
(`agent.unqueue`) which the user then left out, with its extracted text, by the name its marker
names. `refused` while a message of the agent's names it, `not-found` for a name of another shape.

#### `agent.file`

`{"agent", "shown"?, "name"?, "offset"?, "length"?}`. A chunk of a file the agent showed (`web`
`show_link`), of a picture written in its message, or of a file whose path it wrote in its message,
named by `shown`, the number of the `agent.link_shown`, `agent.picture_shown` or `agent.path_shown`
event that showed it, or of the file kept of a bot's task's proof, by its `bot.task_proof`, never by a path (`docs/remote.md`, "A file an agent showed"):
`{"mime", "size", "offset", "data"}`, `data` at most 512 KiB (`length`, 512 KiB by default and at
most, so that a chunk in base64 fits a link's frame) of the file from `offset` (0 by default), in
base64; nothing past its end. `mime` is a picture's or a video's by its extension, else
`application/octet-stream`. `not-found` when `shown` is no file the agent showed (a folder, an
address); `refused` when a picture of a message is no picture by its extension, when a read of
the session refuses its path in every mode where it leads now (a login, Flottille's keys), when it
is a file of secrets or of a repository's own folder (`.env`, `.git`: kept on its machine), when
it is larger than 2 GiB, or when it is no longer a document at the path shown (a link, a folder
made a link, a folder, a program, a file with several hard links); a document edited since is
sent as it is now. The machine serves 2 MiB a second, all askers together: a chunk
waits its turn up to 3 seconds, and past that, or when 8 calls are in flight, the call is `refused`
at once with a sentence starting `busy:`: ask again. A file of another machine (`machine` of its
event) is asked of it by this one, and refused while it is off.

With `name` instead of `shown`, a chunk of a file the user attached to a message of the agent's
(`agent.send`, `files`), by the file name its marker names (without the `.txt` of an extracted
text): the same answer, `mime` `application/octet-stream`; `not-found` for any other name, `refused`
for a file a desktop would run. `invalid-params` with both, or neither.

#### `agent.cancel`

`{"agent"}`. Cancels the turn that runs: `{"agent", "cancelled"}`, `cancelled` false when no turn
ran. The turn then ends `cancelled`. `refused` for a child: only its parent cancels its turns,
and the sentence names its root.

#### `agent.stop`

`{"agent"}`. Stops an agent and what it launched, deepest first (`docs/agents.md`, "The tree"): a
root, or a child an agent launched, which its launcher hears of (#1537): `{"agent"}`, the agent
once ended. `refused` when it is in a final state.

#### `agent.resume`

`{"agent"}`. Starts an ended or failed root again on its own session: `{"agent"}`, the root once idle again
(`agent.resumed`, `docs/events.md`). It keeps its id, its epoch, its conversation and its session;
nothing is sent to it, and the next message (`agent.send`) starts its process, which resumes or
loads the session as after an idle release (`docs/agents.md`, "How an agent runs"). Its children
stay ended. Its next prompt starts with a
`resume` delivery saying the user stopped it, or that it failed and why, and naming its requests
cancelled then. `refused` for a child (the sentence names its root), an agent that has not ended,
one whose agent can neither resume nor load a session, that never opened one or
whose session was forgotten (7 days after it ended), one whose workspace or project is gone: what
`resumable` says, in short (`agent.tree`); and one whose last process is still stopping
(`stopping`), with a sentence to try again in a moment.

#### `agent.reload_tools`

`{"agent"}`. Reloads a root's tools (`docs/tools.md`, "When the tools change"): `{"agent",
"after_turn"}`. Its process is let go between turns, as after an idle release
(`agent.released`, reason `reload`), and the next message starts the next one, which resumes or
loads its session with the tools its role has now. A turn that runs is never cut: the process goes
once it ended (`after_turn` true), the prompts waiting going to the next process. The next
process's prompt carries a `tools` delivery: the whole list of the tools the agent has now, one
line each with its actions and the first sentence of its description, then what changed since the
last list the agent was given, by tool, when anything did, whatever its agent does with
`list_changed`. Until that process takes it, the reload waits: `tools_reload` of the agent
(`agent.show`, `agent.tree`) is true, and `agent.tools_reload` says when it is asked and when it
is taken (`docs/events.md`). Its children keep their processes. `refused` for a child (the
sentence names its root) and an agent in a final state.

#### `agent.compact`

`{"agent"}`. Compacts the agent's conversation (`docs/design.md` §5.8): the compactor summarises
it and the agent goes on in a new session from its brief, the summary and its latest messages.
`{"agent", "after_turn"}`: it starts at once between turns, or once the turn that runs ended
(`after_turn` true); asked again before it starts, nothing more happens; asked while the
compactor works, `refused` (a compaction runs). Its prompts wait while the compactor works, and a
turn that started before is never cut: the new session follows its end. A compaction by hand
needs no threshold, no margin and no notice seen. `agent.compacted` says it is done, `agent.compaction_failed` why it failed, in
which case nothing changed. `refused` when there is no compactor (none chosen, or none could be
picked), and for an agent in a final state.

#### `agent.rename`

`{"agent", "title"}`. The user names a session (`docs/tools.md`, "The session's title"): the title
replaces the first line of its first message and any its agent gave, and from then on the agent's
`session_title` is refused; the user may rename it again. The title is trimmed and masked of
secrets; an empty one or one on several lines is refused (`invalid-params`), and so is a child,
whose title is its `agent_launch` title. `agent.titled` is emitted with `by` `user`. Answers
`{"agent", "title", "by": "user"}`.

#### `agent.ending`

`{"agent"}`. Reads, changing nothing, what ending the session of `agent` ends besides it: the
sessions it leads and theirs in turn, in its project and in others, those that have not ended
(`docs/tools.md`, "The pilot ends"). Answers `{"agent", "sessions": [{"id", "title", "project",
"workspace", "state", "losses", "machine"?}]}`, `workspace` `null` in the project's folder, `state` what its
workspace holds that is not saved, as `project.removal` says it (`clean`, `uncommitted`,
`unpushed` or `unknown`), `losses` each as a sentence. A session it leads on another machine,
which ends there with it, is listed too, with `machine` its name, `project` its project there and
`state` and `losses` as that machine reads them, asked there and awaited 3 seconds at most:
`state` `unknown` and `losses` `["unknown (on <machine>)"]` when it is off, does not answer in
time or is a machine of before (`docs/remote.md`, "A tree across machines"). The repositories of their
own standing in these workspaces are read for 2 seconds in all: one that was not is said whole
(`docs/workspaces.md`, "What a removal says it would lose"). The window reads
it for its confirmation, each session on another machine said with its machine.

#### `agent.detach`

`{"agent"}`. Takes a session an agent started (`launched_by`, led or handed) away from that agent,
at once (`docs/tools.md`, "Detach"): the agent's `session` subscription ends and it is told once
(a `detached` delivery, `the user detached the session "<title>" …`); `launched_by` and `led_by`
become `null` and `detached_from` keeps that agent's id; its questions go to the user; the two
need the user's leave to write to each other; the chain rule no longer holds; the session is told
by a `detached` delivery that it is the user's alone. Its first message stays the agent's words.
`agent.detached` is emitted. Answers `{"agent": {...}}`. Refused, saying why, for an agent no
agent started (a root of the user's, a child) and for one already detached. There is no undo.

#### `agent.mode`

`{"agent", "mode"}`, `mode` `ask`, `auto` or `full`. Puts the agent's tree in that mode
(`docs/design.md` §7.1): how the gate answers the calls it holds from then on; in `full` every
call to judge and every base call passes without a request, and what the gate refuses stays
refused. A tree has one mode, its root's: a
child named switches its root, and every agent of the tree reads the root's mode at each call
(an agent's `gate_mode` is its root's). Its agents on other machines take it too: the answer
comes once the linked ones did, 5 seconds at most, and one that is off takes it when it is back.
The user is told of each agent still in Full there while its tree left it (`remote.mode_waiting`)
(`docs/remote.md`, "Starting a session on another machine"). A new session starts in the default mode of new sessions (Auto
unless set) unless the user's `agent.start` names its `gate_mode`, and a session an agent starts takes the mode of the tree that started it
(no tool of an agent names one); the mode is kept when it resumes. Answers `{"agent"}`, the root, with its `gate_mode`, and emits
`agent.gate_mode_changed` for the root (`docs/events.md`).
`invalid-params` for another mode, `not-found` for an agent that does not exist. The user's door
alone reaches it: no tool of an agent changes a mode.

#### `agent.pin`

`{"agent", "pinned"}`. Pins a root session (`pinned` `true`), or unpins it: a pinned session is
never ended for inactivity, whatever its dates (`docs/design.md` §5.7); the user's `agent.stop`
still ends it. The pin is the root's, kept in the store across restarts, of an ended session as
of a live one. Answers `{"agent"}` with its `pinned`, and emits `agent.pinned` (`docs/events.md`)
when it changed. `refused` for a child (`only a root session can be pinned`), and nothing changes;
`invalid-params` when `pinned` is not a boolean. The user's door alone reaches it: no tool of an
agent pins a session.

#### `agent.quota_resume`

`{"agent", "resume"}`: whether this session, which waits for its quota's reset, is resumed at it
(`docs/design.md` §5.9), whatever the setting says. Answers `{"quota"}` as `agent.show` says it,
and emits `agent.quota`. Refused for a session that does not wait and for a child. A bot's page asks
it too, and `agent.quota_try`.

`quota` of `agent.show`, `agent.list`, `agent.tree` and of a bot is null for one that does not wait,
else `reset_at` (null when it is not known), `sentence`, what its provider says to do when there is no
reset to wait for (null otherwise), `resume`, whether it goes on by itself then, `limited_at`,
`limit`, the limit's name (`Weekly`, `5-hour`, `Opus`; null when it is not known), `account`, the
account it is of (`Claude`, `Claude · work`), `tried_at`, when its last try was refused, `again_at`,
when one refused alone tries again, `waiting`, how many things came for it meanwhile, the user's
messages aside, `continuing`, where it is about to go on (`Claude · home`; null otherwise), and `other_accounts`, whether it is a bot's whose settings offer another account. `limit_near`, on a session's line only while there is one, is the window of its account used the
most, from 90%: `limit`, `used` (percent), `reset_at`, `account`.

`places`, on the line of a session of the user's or a led one while its machine has more than one, are the accounts and the
providers it may run on, the one it is on first: `provider`, `account` (empty for a provider that has one), `title`,
`used` in percent (null until a session on it said it), `runs`, whether it is there, `next`, whether it goes there with its next
turn, `waits`, why it does not yet (`not signed in`, `not ready`, `removed`; null otherwise), and `continues`, whether `agent.account` takes it.

#### `agent.quota_try`

`{"agent"}`: this session, which waits at a usage limit, tries now with what waits for it, in one turn
(`docs/design.md` §5.9). Answers `{}`; refused again, it waits on. Refused for a session that does not
wait and for a child.

#### `agent.account`

`{"agent", "provider", "account"?}`: this session goes on on `account` of `provider` (`docs/agents.md`, "A change
of account"), at once when it waits at its usage limit, else with its next turn. Named where it is, a change
that was to come is given up. `account` is named for a provider that has several here, never chosen: left out, it is refused with those
there are. Answers `{"on", "changes", "now"}`: the place as it is said, whether it is to change, and whether at once. The events
are `agent.account_pending`, then `agent.account_changed`. Refused, naming where it can go, for a place that cannot run now or
whose own limit is reached; for a child; and for a session that ended. A bot's is `bot.set`.

#### `agent.waiting`

`{"agent"}`: what came for it while it waits at a usage limit, the oldest first, the last 50:
`{"waiting": [{"id", "kind", "at", "text"}], "more"}`, `text` the start of what it will read, masked of the secrets of its
place, `more` how many older ones are left out. A bot's too.

#### `agent.options`

`{"agent", "model"?, "effort"?}`, at least one of the two. Changes the model and the effort of a
running agent between turns (`docs/agents.md`, "The options"); its provider is `agent.account`'s to change. The
change is checked as an agent's start is, against the models its provider is known to offer, then
held as the agent's `pending` options and set on its session before its next prompt: at once when
it is between turns, once its turn ends otherwise. Answers `{"agent", "after", "dropped"?}`, the
agent with its `pending` options, the event number to follow the change from, and, when a model
change made a pending effort the new model does not offer go, a sentence that says so; the events
are `agent.options_pending`, then `agent.options_taken` or `agent.options_refused`
(`docs/events.md`).
`refused` for an agent that has ended or failed, a model its provider is known not to offer, and an
effort its model is known not to offer, each naming what is offered; `invalid-params` when neither
is named; `not-found` for an agent that does not exist. A child can be changed as well: its parent
does it with `agent_send` (`docs/tools.md`).

#### `agent.tree`

`{"agent", "to_agent"?}` (`to_agent` as for `agent.status`). The whole tree of the agent's root, each agent before its children:
`{"agents": [{"agent", "doing", "waiting_on", "needs_user", "questions", "context", "context_tokens", "queued", "answering", "extensions", "attention", "asks", "launcher_questions"}]}`.
The sessions an agent of the tree leads (`led_by`, its lasting launches) are its children too,
each after its launcher's own children and followed by its own tree, at any depth (#1537,
`docs/remote.md`, "Machines are one"): such a session is no root of its own in `agent.trees` while
its launcher's tree is listed there. `agent` is the agent in short
(`id`, `provider`, `account`, `role`, `title`, `project`, `workspace`, `parent`, `launched_by`, `led_by`, `detached_from`, `routine`, `launched_from`, `depth`, `epoch`, `state`,
`state_reason`, `created_at`, `active_at`, `exchanged_at`, `ended_at`, `waiting_on_answer`, `pinned`, `model`: the model it
took at the last start of its process, else the one asked, `null` for the agent's default before it
started; `effort`: the same for its effort; `pending`: `{"model", "effort"}` the user changed to and
the session has not taken yet, `null` when nothing waits; `resumable`: whether `agent.resume` takes it once its last process is gone; `stopping`:
whether the process of an agent that ended is still stopping; `images`: as in the agent's full
form; `tools_outdated`: whether its running session runs an older list of tools than its role
has, which a restart replaces, `docs/tools.md`, "When the tools change"; `tools_reload`: whether
a reload of its tools waits for its next process, `agent.reload_tools`; `compacting`: whether Flottille's compaction of it runs, the compactor at work or the agent writing its handoff, from `agent.compacting` to `agent.compacted` or `agent.compaction_failed`; `tidying`: only while a bot tidies its memory (`docs/bots.md`, "Its compaction"), `{"holds"}`, whether what the user writes now waits for it, and `bot.tidying` says each change; `quota`: `null`, or while the root waits for its quota's reset `{"reset_at", "resume", "limited_at"}`, `resume` whether it will be resumed then, `docs/design.md` §5.9; `blocked`: `null`, or while the agent is at rest (between turns, asking nothing) and one of its open subscriptions waits on a person, `{"by", "why", "on", "since"}`: `by` the names of the people (a pull request's reviewers asked and not given yet, other than the user; a ticket's assignees other than the user), as the forge or the tracker names them, never an account id or an e-mail, `why` what for, in words (`review of #12`, `ticket ABC-1`), `on` what it is, as data to read instead of the words: `{"kind": "pull_request", "repository": "api", "number": 12}` (`repository` the repository's path in the project, as `workspace.forge` says it: #12 of another repository is not it; a daemon of before leaves it out) or `{"kind": "ticket", "key": "ABC-1"}` (the key as `why` says it, `#5` for an issue; a client of before this field reads `why` only), `since` when it came to rest with that subscription, in milliseconds; a subscription to checks, a run, a wake or a session waits on no one, `docs/design.md` §10, "Blocked by others", and `agent.blocked` says each change; `checks`: only while the agent is at rest and checks still run on the open pull request it subscribed to the checks of, else on the one its subject has, `{"pull": "#12", "ended": 3, "of": 4}`, `agent.blocked` saying each change; `waits_for`: `null`, or while a session a bot leads is at rest, what it waits for, in words, `waiting for #12: checks`, `docs/bots.md`, "What it waits for"; a daemon of before leaves it out; `goes_on_until`: `null`, or, for one an agent of another machine launched that is at rest and goes on by the same rule, until when, in milliseconds (the largest signed 64-bit number for what ends by itself), which that agent's machine counts on; a daemon of before leaves it out); `doing` a sentence of what it does
(`working`, `idle`, `compacting the conversation`, `running \`cargo test\` for 12 min`, `waiting for approval #3`, `failed: …`);
`waiting_on` `parent` for a child whose request or question waits for its parent, `pilot` for a
led session whose question waits for its pilot, `user` for a root whose own does, `subscription` for an agent between turns that has an open subscription (`doing` then
says `waiting for #12: checks`, `#12 of api` when the project has several repositories, `waiting for its wake in 20 min`), else `null`; `needs_user`, for the root, whether a request of its tree or its
own question waits for the user; `questions`, for a root, its questions to the user that wait for
the answer, the oldest first, each `{"seq", "at", "question", "questions", "routine"?}` (the number of its
`agent.asked` event, when it was asked, the ask as one text and each of its questions with their
options, masked, as `agent.asked` has them): each asked while the root waits that no message of
the user written after it, and taken by the root, answered (an answer from an ask's card,
`agent.answer`, answers that ask alone), and that no replacement or resume of its session came
after (a message written before a question does not answer it), without the asks the user answered
from their card, whose answers the root has not taken yet (`answering`), empty once it ended; `context`, how much of its context the agent used at its last
report (`agent.usage`), in percent, `null` before one and while the window's size is not known;
`context_tokens`, the tokens its context holds at that report, `null` before one; `queued`, for the root, the messages the
user wrote to it that wait for it to read them between its turns (an answer to an ask is not one of
them: `answering` has it), the oldest first, each
`{"delivery", "text", "images", "pictures", "at"}` (its text masked as it is stored, how many pictures go with
it and their names, which `agent.image` reads back, when it was written), empty for a child. For a
message that used commands (`docs/commands.md`), `text` is what the user typed, `commands` the
names of the commands, in the order of their first use, and `received` what the agent will receive
for it; one that quoted passages has its `quotes` too (as `agent.send` took them, masked), `text`
being the user's own words and `received` what the agent will receive. `answering`, for the root,
the asks answered from their card (`agent.answer`) whose answers it has not taken, each `{"question", "delivery"}`: they no
longer wait for the user (`questions`, `needs_user`, its notification), and do again once `agent.unqueue` takes the delivery back; empty for
a child, absent from a daemon of before. `extensions` is what the extensions active in its project say of it, each under its name
(`docs/extensions.md`, "Data"), `{}` when none does.
`attention` is the most urgent mark of the agent and of everything under it, `null` when none has
one: `{"state", "agent", "why"}`, `state` `needs_user` (a request held for the user, `why` `a
request`, or a question to them, `a question`), else `running`, else `waiting` (on its launcher or a
subscription), `agent` the agent that has it (the first in the tree's order, the agent's own before
its children's); a session's `needs_user` is true when its `attention` is. `asks` is the short text
of the question the agent asked its launcher (`waiting_on` `parent` or `pilot`), `null` otherwise,
and `launcher_questions` those questions as `questions` gives them, which the user may answer too
(`agent.answer` takes a child's question while it waits).

#### `agent.read`

`{"agent", "after"?, "to_agent"?}` (`to_agent` as for `agent.status`). A page of the agent's conversation, any agent of a tree: `{"agent", "name",
"lines", "after", "more"}`. `lines` are what the agent was sent, what it said, its tool calls, its
turns' ends and its reports, each led by `#<n>`, the number of its event (a reply streamed in
pieces is one line, led by its first piece's, and masked once joined; two messages are two lines),
at most 30,000 characters of them in all, a line of 2,000 at most: a longer reply goes on, whole,
on the next lines; `name` is the agent as another is told of it (its title and its id);
`after` is the number to read on after, and `more` whether the page stopped before the end of what
is stored. `agent_status` with `action: conversation`, of the agents' tools, gives the same page to a parent.

#### `agent.messages`

`{"agent", "last"?, "before"?}`. The last messages of a conversation as data, oldest first, for a
client that shows a short one: `{"agent", "messages", "more"}`. `agent` is a session's, a
sub-agent's or a bot's id, or a bot's name; the answer gives its id. `last` is how many (20 when
left out, 1000 at most), as many as fit in one answer ("What one answer holds"), and `before` asks
for the last ones before that event: the `seq` of the first message of a page gives the page before
it, `more` saying whether there is one. A message is what the window's page of the conversation
shows as one, **Show its work** off for a bot, by the same code:

```json
{"seq": 41, "at": 1798020000000, "from": "agent", "kind": "message", "text": "The export is **merged**."}
```

- `seq` is the number of its event (of its first piece, for a reply streamed in pieces), `at` when
  it came, in milliseconds. One event may hold several messages, which share its `seq` and are
  always in the same page, so a page may hold a few more than `last`.
- `from` is `user`, `agent` (the one whose conversation it is), or the name of the bot, the session
  or the parent agent that wrote to it, `agent` then holding that one's id when it is known.
- `kind` is `message`; `question`, one the agent asked the user, with `questions` as `agent.asked`
  has them; or `answer`, the one the user gave from its card, `asked` being that question's `seq`.
- `text` is whole, in Markdown, masked as it is stored (only a message too long for one answer
  alone is cut). The user's is what they typed: `commands` names the commands it used, `quotes` the
  passages it quoted and `images` its pictures (`agent.image` gives each back), each only when there
  are some.

A bot's are what it told (`tell`), what it asked, and what the user wrote; a session's, the messages
it received and all its agent wrote, the reply under way as far as it is. Neither has the steps,
the thoughts, the reports, Flottille's own lines, nor what the agent wrote to another session. The
events that say a new one are `agent.told`, `agent.asked` and `agent.prompted`, and `agent.message`
for a session's reply, whole at `agent.turn_ended`.

#### `agent.page`

`{"agent"}`. The page an agent is on, whichever of the user's machines it runs on, for a client
that opens one from its id: `{"agent", "machine"}`, `agent` its root's id and `machine` the name of
the root's machine, `null` for this one. A root's page is its own; a sub-agent is on its root's, a
child launched on another machine on its launcher's root's, and an agent of a bot's on the bot's
(`agent` is then the bot's id). The sessions of another machine are those it last listed, with their
trees as their ghosts hold them, that machine on or off. `not-found` when no machine has it;
`refused`, naming the machines, when several have an agent of that id.

#### `agent.status`

`{"agent", "to_agent"?}`. What one agent is and does, for a client that shows one agent: `{"agent", "name",
"line", "doing", "waiting_on", "needs_user", "questions", "messages"}`. `agent` is the agent in
short as in `agent.tree`, `line` a sentence of what it is and does with its last sign of activity
and its context use, `doing`, `waiting_on`, `needs_user` and `questions` as in `agent.tree`, and `messages` its last
messages, the oldest first, each cut at 600 characters.

`to_agent: true` says that an agent outside Flottille reads the answer, not the user: `flottille mcp`
sends it, with `agent.status`, `agent.read`, `agent.tree` and `agent.trees`, and no other client
does (#2541). The texts of the answer are then masked of the secrets of the places of the agents it
tells of, each waited for a second at most. An agent whose place cannot be read is given by its
`agent` (`id`, `role`, `project`, `workspace`, `parent`, `state`, `depth`), `waiting_on` and
`needs_user`; its `line` and `doing` say its state, and that the rest `cannot be shown yet`, as does the one
line of `agent.read`, whose `after` stays the one asked; `can no longer be shown` once its workspace was
removed. Left out, the answer is the user's, as it
always was. A daemon of before refuses it as an unknown field: the door then asks without it, and
shows the agents' states alone.

#### `agent.list`

`{"project"?, "live"?, "ended"?, "cursor"?}`. Every agent, or the project's, in short as in `agent.tree`:
`{"agents", "more", "cursor"?}`, as many as fit in one answer ("What one answer holds"), `more` saying that
some were left out: every agent is listed by creation, oldest first, and the newest are kept; the
live list holds its live trees, then the roots that ended (the latest end first), and its first are
kept. With `live: true`, the agents of the trees that are not over only (a live agent and
every agent under it, ended ones included, with the sessions its agents lead), and the roots that
ended: each one still kept to be resumed, and the `ended` (0 when left out) that ended last among
the others, the sessions an agent leads counted out. What the window shows, read in a few queries
however many agents ever ran (#1744).

With `cursor` (empty for the first page), the same agents by pages, all of them by creation, oldest
first, which no end and no resume moves ("What one answer holds"); without it, an answer that left
some out gives no `cursor`. With `live` and `cursor`, a field of an agent that is `null` is left out
of its row: this list is read again at each event by every open window.

#### `agent.trees`

`{"project"?, "ended"?, "before"?, "to_agent"?}` (`to_agent` as for `agent.status`). A page of **root** agents, newest first, each with its status
(as `agent.status`) and its whole tree (as `agent.tree`), in one answer: `{"trees": [{"status",
"agents"}], "more", "hidden"}`. The live roots only, unless `ended` is true. A page holds at most 20
roots, and fewer when they do not fit in one answer ("What one answer holds"); `more` says whether roots follow, and `before` (the id of the last root of the page before)
reads on after it, even if that root has ended since. `hidden` is how many ended roots a live-only
listing leaves out. A session an agent leads is in its launcher's tree, unless that tree is not
listed (another `project`, or a launcher that ended in a live-only listing): it is then a root of
its own, so that what it needs of the user is still said. `refused` when `before` is not a root agent. The pilot door's `agents_list` and
`agent_status` are built on it. A live-only listing reads the live trees alone, never the agents
of the trees that are over.

`{"needs_user": true, "project"?}` answers only which sessions need the user: `{"sessions": [<id>,
…]}`, the oldest first, those the trees say `needs_user` of: a live session that asks the user, or
whose tree holds a request that waits for them, and the sessions whose agents lead it, at any depth
(#2485). It is what an open window reads again at each event, on any machine: one answer however many
sessions run, a few bytes for each that needs the user. `invalid-params` with `ended` or `before`. A
daemon of before refuses `needs_user` as an unknown field, and the window then reads the trees page
by page.

#### `agent.show`

`{"agent", "after"?, "before"?}`. `{"agent", "events", "more"}`: the agent, and a page of its
events, oldest first: at most 1000, the first ones (those numbered after `after` when it is given),
or with `before` the last ones numbered before it, as many of them as fit in one answer ("What
one answer holds"). `more` says whether events remain past the page: newer ones, or with
`before` older ones.

### The run methods

The commands the agents run with `run` (`docs/tools.md`), and the tasks the user runs with
`task.run`, as the user sees them. A command in a result:

```json
{
  "run": "5d2c0f1a9b3e",
  "agent": "3f9a1c0b7d2e",
  "root": "3f9a1c0b7d2e",
  "project": "app",
  "workspace": "login",
  "name": "server",
  "line": "npm run dev",
  "by_user": false,
  "block": null, "begun": 1,
  "folder": "/home/me/.local/share/flottille/workspaces/app/login",
  "state": "running",
  "exit_code": null,
  "signal": null,
  "stopped_by": null,
  "started_at": 1792843730808,
  "ended_at": null,
  "ready": "starting",
  "url": "https://login.app.localhost",
  "url_error": null,
  "last_line": "listening on :3000"
}
```

`name` is the task it runs, `null` for a line of the agent's. `by_user` is `true` for a command of
the conversation the user ran (`run.start`): a run of its `agent`. `agent` and `root` are `null` for a
task the user ran; `project` is always the project's; `workspace` is its agent's, or for a task the
user ran, the one it runs in (`null` in the project folder). `state` is `running`,
`exited`, `stopped` or `interrupted` (`docs/events.md`, "The events of a run"), and `stopped_by`
who stopped one stopped or interrupted, as that event says it (`null` for any other end, and for a
run stopped before it was kept). `ready` is
`null` for a run of a task that says no ready, else `starting`, `ready`, `missed` (it ended before
it was ready) or `down` (it was ready and stopped answering, its process still running; it stays
`down` once it ended so); `url` its address, `url_error` why it has none when its task's line for it failed
(`docs/projects.md`, "Tasks"). `last_line` is the
last line of its output with something on it, masked of secrets and as the program wrote it
(colours included), cut at 300 characters. `needs_stopped` lists the services its task needs that
stopped while it runs (`run.needs`). `tail` is the last 20 lines
of its output (a list of texts, masked and as written, each cut at 300 characters), which a result
card in the conversation shows folded, a running command's as well as one that ended. `block` is the client's name
for the block of a message it was run from (`run.start`), `null` for any other, and `begun` how many of
that block's commands were started.

#### `run.list`

`{"project"?, "tree"?, "ended"?, "user"?, "cursor"?}`. `{"commands": [...], "more", "cursor"?}`: the commands running,
oldest first, the first that fit in one answer ("What one answer holds"). With `project`, the project's, the user's included; with `tree`, an agent's id, those of the
agents of its root's tree, the tree `agent.tree` shows (the sessions an agent of it leads are of
it, #1887), and the tasks the user ran in the root's place (its workspace, or the project folder);
without either, every one. With `user` (and `project`, required), only
the tasks the user ran in the project, as its page lists them. With `ended`, the commands that ended and were not dismissed come after them,
the last 30 to have ended at most, and none for a tree whose root ended or failed: they go with
their session, and the daemon forgets them when the session is over for good (`docs/tools.md`)
(`not-found` when `tree` names no agent).

#### `run.output`

`{"run", "tail"?}`. The command without `root` and `workspace`, with `output`, the last
`tail` lines (200 by default, 1 to 1000) of what it wrote, standard output and error together, masked
and as the program wrote it, and `earlier`, whether lines before them were left out. Of a
command running, what it wrote so far. `not-found` when there is no such run.

#### `run.check`

`{"agent", "line", "language"?, "block"?}`. What `run.start` would run for the same `line`, read by the same code,
for **Run** to say: `{"commands", "shell", "words", "folder", "project", "workspace", "machine",
"refused", "last"}`. `line` is a shell block of a message: one command, or several with a new line or
`&&` between two, and the `cd`s that say their folders. `commands` is those it runs, in order, each
`{"words", "folder"}`: `words` the program then each argument as it is given, `folder` where it runs
(`~/…` in the user's home, the real folder where a link leads elsewhere). `shell` is, for a block that
needs one, the text it is given (`commands` is then empty), else `null`. `language` is the shell the
block is marked with: one that needs a shell is refused unless it is `sh`, `bash` or `shell`, in any
case, and when it is not said. `words` is that of a block of
one command, and empty for any other, so that a client older than `commands` (#2445) never runs the
first alone. `folder` is where the block starts, `project` and `workspace` its place (`null` for a
bot, and where a `cd` led out of it; `workspace` also in the project folder), `machine` this machine's
name (`null` when it has none for the user's others), and `refused` why none of it runs, in the user's
words, `null` when it does. `last` is the last run of the block the client names `block` (a name of
its own, the same for whoever reads the conversation), as `run.list` gives it, dismissed ones
included; `null` with none. It starts nothing. `refused` as an error for an unknown agent.

#### `run.start`

`{"agent", "line", "read", "language"?, "block"?}`. `{"run": {...}}`, answered as it starts: the user runs a block
of the conversation of `agent` (**Run** on a shell block, #2140). `read` is `{"words", "folder",
"machine"}` as `run.check` gave them, with its `commands` for a block of several, or its `shell`:
when the machine now reads any of them otherwise, nothing starts and the error's code is `changed`
(`the place changed since you read it: nothing ran`), for the client to check again. It is the user's
word, so the gate is not asked, and the run is the agent's, with `by_user`: it is in its runs,
`run_status` reads it, and its end is delivered to it (`command-ended`). `block` is kept with the run.
How the block is read, when it is given to a shell, what is refused, who may ask and what environment
it has are in `docs/tools.md` ("Tasks and runs"); the run's `line` is the words read, written so that
a shell reads them the same, its commands joined by ` && ` with a `cd` where the folder changes, or
the text given to a shell. A block is one run: the next command starts once the one before exited with
0 (`run.step`), and the exit code is the last one's that ran (127 for one that could not start, which
`begun` counts); one given to a shell ends where `-e` ends it. Of
several, each is written as `$ <command>` above its output. `refused` with the reason `run.check`
gives, or when the program cannot be started. Emits `run.started`, then `run.ended`
(`docs/events.md`).

#### `run.stop`

`{"run"}`. `{"run": {...}}`: stops the command and everything in its process group (`SIGTERM`, then
`SIGKILL` 5 s later, as `run_status` with `action: stop` does) and answers once it ended. The
agent that started it, if one did, is told the user stopped it (`command-ended`, `docs/tools.md`). A command that
already ended is answered as it is. `not-found` when there is no such run.

#### `run.restart`

`{"run", "read"?}`. `{"run": {...}, "notice"}`, the new run: for a block the user ran (`run.start`), its
commands and folders as they were kept, nothing read again. It stops the command if it runs (as `run.stop` does,
and waits for its end), then starts the same line again in the same place (the same project,
workspace, repository and folder, the same task if it was one, with the environment of a command
started the same way, no shell) and answers with the new run, which keeps who started the first: a
command of an agent stays that agent's, and the agent reads it with `run_status` and is woken when it
ends; a task the user ran stays the user's. The agent is told (`command-ended`, `docs/tools.md`)
that the user restarted it and what the new run's id is, each time a restart happens, also when the
agent was already told that the first run ended; if the command was stopped and the new run could
not start, it is told that too and why. It is the user's act, so the gate is not asked, and a
restart never carries a push approval: the new run starts unlifted, as a command of the user's does,
whatever the first one was let to do. A command that already ended is started again too. A command of
an agent that has ended (or is gone) restarts as a run of the user's, with no agent, and `notice`
says so; otherwise `notice` is `null`. `not-found` when there is no such run; `refused` when its
line cannot be started again (the task is gone, or the line holds a secret its stored form masks),
or when the run is already being restarted (`run R is being restarted`): the command is then left as
it was. A start that fails after the stop (the program cannot be spawned) is refused too, but then
the command is stopped; its agent is told so. A task whose line, folder, variables or needs are no
longer those the run was allowed to is refused as `changed`, the run left as it was: the message
says what the task runs now, and the names of the variables that changed, never their values; the
error's data holds it, `{"says": [...], "read": "<digest>"}`.
The same call with that `read` runs it as it was said; edited again meanwhile, it is `changed`
again. Emits `run.ended` for the first, if it ran, then `run.started` (`docs/events.md`).

#### `run.dismiss`

`{"run"}`. `{"run"}`: a command that ended is no longer listed with `ended`, and `run.dismissed` is
emitted. `refused` while it runs; `not-found` when there is no such run.

### The subscription methods

What an agent waits for (`docs/design.md` §5.6), as the window's rail shows it and lets the user end
it. The agent's own way is the `forge` and `tickets` tools (`docs/tools.md`).

#### `subscription.list`

`{"tree"?, "cursor"?}`. `{"subscriptions": [...], "more", "cursor"?}`, the open ones, the oldest first, the first that fit
in one answer ("What one answer holds"). With `tree`, an agent's id,
those of the agents of its root's tree (`not-found` when it names no agent); without, every one. Each
is `{"id", "agent", "source", "named", "target", "events", "from", "created_at", "expires_at", "paused"}`: `named`
says what it watches (`pull request #12 of api, workspace login`, a repository that is the project's
folder named by the project; `ticket #5 of api`, `ticket ABC-1`; `wake: <why>`), `target` is the
source's own (`forge`: `project`, `workspace`, `repository`, `number`; `tickets`: `project`,
`repository`, the tracker's, empty for Jira, and `key`, `5` or `ABC-1`; `timer`: `why`,
its `number` and, when a date was asked, `at`, the hour of the machine's clocks (`2027-01-11 08:30`),
`expires_at` being when it wakes; `session`: `session` and `title`, the session followed, with no
end of its own, and, for a following alone, `waits`: what that session waits for the user, oldest
first, each `{"kind", "number", "what"}`, with `by`, the agent's id, for one an agent below the
session asked (its `what` naming it), `kind` being `call` (a call held for approval),
`connection` (a connection's write asked) or `vault` (a vault entry asked for, `number` the ask's),
`what` what it asks in a few words, masked and cut (`a vault entry asked: staging-login: to sign in
to staging`, the entry named, never a secret), `[]` when nothing of the user's waits), `from` is `anyone` or `people`, the times are in milliseconds since the Unix
epoch. A subscription with no deadline (one to a pull request or a ticket the agent gave no
`minutes`, a following) has `expires_at` 9223372036854775807 (`i64::MAX`): it lasts until its
target ends. `paused` is true for a following paused because its two sessions wrote to each other
without the user (`docs/tools.md`, "Sessions that talk to each other"), false otherwise.

#### `subscription.cancel`

`{"subscription"}`. `{"subscription": {...}}`: the subscription ends as the agent's `forge unsubscribe`
(or `tickets unsubscribe`) ends it, without a word to the agent but for a wake (a `wake-changed` delivery, read with what wakes it next), and `subscription.ended` is emitted with `why` `cancelled`.
`not-found` when it is not open.

#### `subscription.resume`

`{"subscription"}`. `{"subscription": {...}}`: a paused following resumes as a message of the
user's to either session resumes it: its count starts again, its wakes and the `session_send`
between the two come back, and `session.following_resumed` is emitted. The user's alone: no tool
of an agent does it. `not-found` when it is no open following; `invalid-params` when it is not
paused.

### The wake methods

What the user does with the wakes of an agent, a session's or a bot, as its tool `wake` does and within
the same limits (`docs/tools.md`, "Waking later"). Each answers `{"wake"}`, as `subscription.list` gives
it, and its agent is told with what wakes it next (a `wake-changed` delivery): nobody is woken for it. A
call past a limit is `refused`, with the reason.

- **`wake.add`** `{"agent", "at" | "minutes", "why"}`: a new one, `agent` being an agent's id, or a bot's
  id or name.
- **`wake.change`** `{"wake", "at"? | "minutes"?, "why"?}`: another hour, other words or both, what is not
  given staying as it was. The wake has another id from then on, and the same number.
- **`wake.remove`** `{"wake"}`: as `subscription.cancel` of a wake, which clients of before use.

`not-found` when there is no such agent, or no such wake any more.

### The leave methods

The user's leaves for a session to write to another it did not start (`docs/tools.md`, "Sessions
that talk to each other"), as the window lists them where a session's rights are shown and lets the
user take one back. A leave is given only by allowing the first message of the pair
(`approval.approve`).

#### `leave.list`

`{"session"}`. `{"leaves": [...]}`, the leaves that name that agent as the writer or as the session
written to, the oldest first (`not-found` when it names no agent). Each is `{"writer", "session",
"request", "granted_at"}`: `writer` and `session` are `{"id", "title", "state"}`, `request` the
number of the request the user allowed it in, `granted_at` in milliseconds since the Unix epoch.

#### `leave.withdraw`

`{"writer", "session"}`. `{"leave": {...}}`: the writer's next message to that session asks the
user's leave again, and `leave.withdrawn` is emitted. `not-found` when there is no such leave.

### The exception methods

The exceptions a session holds (`docs/design.md` §7.3): a rule of the gate the user lifted for that
session alone, until it ends or the user withdraws it, as the window lists them where a session's
rights are shown and lets the user take one back. An exception is given only by allowing the
request of a call asked with `exception` (`approval.approve`).

#### `exception.list`

`{"session", "tree"?}`. `{"exceptions": [...]}`, the exceptions that agent holds, the oldest first
(`not-found` when it names no agent); with `tree: true`, those of its sub-agents that have not
ended after its own, as the window lists them. Each is `{"session", "title", "rule", "said", "why",
"request", "granted_at", "scope"}`: `session` the agent that holds it, `title` its title or
`null`, `rule` is `force-push`, `merge-blocked` or `forge-state`, `said` what it lets the session
do, `why` the agent's reason as the user read it, masked, `request` the number of the request the
user allowed it in, `granted_at` in milliseconds since the Unix epoch, and `scope` what it covers,
`{"repository"?, "branch"?, "pull"?, "head"?, "blocks"?}`: the repository and branch of a forced
push, the pull request of a merge with its head commit and what blocked it as the card said (a
merge whose head or blockers changed is not covered), `{}` for `forge-state`. A session holds one
exception of a rule: one granted again for it replaces it.

#### `exception.withdraw`

`{"session", "rule"}`. `{"exception": {...}}`: the rule stops that session again from its next
call, and `exception.withdrawn` is emitted. `not-found` when the session holds no such exception.

### `provider.list`

`{"project"?}`. Every provider, in order, as `flottille doctor --json` reports it, with what it
offers (`docs/agents.md`, "Providers"), and, for a project, the provider and model its agents get
when they name none:

```json
{
  "providers": [
    {
      "name": "claude",
      "title": "Claude",
      "enabled": true,
      "ready": true,
      "why": null,
      "why_kind": null,
      "warnings": [],
      "warning_kinds": [],
      "program": {"name": "claude", "present": true, "path": "/usr/bin/claude",
                  "version": "2.1.295", "checked": "2.1.295"},
      "login": {"present": true, "path": "/home/user/.claude/.credentials.json", "api_key": null},
      "override": null,
      "check": null,
      "checking": false,
      "models": [{"id": "sonnet", "name": "Sonnet", "efforts": ["low", "medium", "high"], "default": true},
                 {"id": "opus", "name": "Opus", "efforts": null}],
      "models_outdated": false,
      "models_learning": false,
      "images": true,
      "accounts": [
        {"name": "Default", "folder": "/home/user/.claude", "signed_in": true, "active": false},
        {"name": "Work 1", "folder": "/home/user/.claude-work", "signed_in": true, "active": true,
         "shown": "Studio", "limits_at": 1798200000000,
         "limits": [{"minutes": 10080, "used_percent": 22, "resets_at": 1798300000000}]}
      ],
      "sign_in": {"variable": "CLAUDE_CONFIG_DIR", "command": "claude", "then": ", then /login",
                  "key_overrides": true}
    },
    {"name": "opencode", "title": "OpenCode", "enabled": false, "ready": false,
     "why": "is not enabled (`enabled = true` under [opencode] in providers.toml enables it)", "…": "…",
     "models": null, "models_outdated": false},
    {"name": "codex", "title": "Codex", "enabled": false, "ready": false,
     "why": "is not enabled (`enabled = true` under [codex] in providers.toml enables it)", "…": "…",
     "models": null, "models_outdated": false}
  ],
  "project": {"name": "app", "provider": "claude", "model": "sonnet"},
  "judge": {"provider": "claude", "model": "haiku"}
}
```

`why` is `null` when the provider's agents can run, else a clause after its name that says why
not and what to do. `why_kind` tells what that is about, `null` when they can: `disabled`, `absent` (its
program is not found), `system` (it cannot run bare on this system), `machine_settings` (the machine has settings
of its own for it), `newer` (its start check saw a tool or an address Flottille does not know), `misdeed` (it
saw something else it refuses) or `unchecked` (the check could not be made). The window says each in words of
its own, with `why` under its details; a daemon of 0.7 says none. `warnings` say what may stop its agents that the daemon cannot tell for
sure: a version other than the one Flottille was checked against, no sign-in it can see, and the
sign-in line of the provider (`Codex's login expired: sign in again (run codex login)`) when its
agent refused to list its models for no login: it stays while its program, its API keys and its
sign-in file are those the listing was refused in, and goes once a listing is read (`models`
stays `null` until then). For Codex, also the switches of its bare mode it said it ignores at its
last start; for OpenCode and Codex, the tools they offer and the addresses they ask for that the user
accepted, and `allow_unqualified_version` when it is set, which no longer counts.
`check` is what the start check of OpenCode or of Codex found (`docs/agents.md`, "The start check"):
`{"passed", "refused_tools", "accepted_tools", "refused_addresses", "accepted_addresses", "consent",
"unknown_features"}`: the tools it offers that Flottille does not control, and those the user accepted by
name in `providers.toml` (`accept_tools`); the same of the addresses it asks for (`accept_addresses`); the
lines that would accept what is refused, empty when nothing can; and, for
information, the features of Codex that are on and that Flottille does not know; `null` for Claude, and while it is not known. When it failed, `why` says
what was found (`is not ready: Codex offers `x`, which Flottille does not control (…)`). `checking`
is `true` while the check runs: the list never waits for it, starts it when it is not known, and an
agent started meanwhile waits for it, so that `ready` is not `false` for that alone.
`provider.checking` says when it starts and ends. `program.checked` is `null` for OpenCode and Codex: no
version of them is known to be right or wrong.
`warning_kinds` is an array as long as `warnings`, in the same order, that tells what each
warning is about: `version` (a version other than the one Flottille was checked against),
`sign_in` (no sign-in it can see, or the sign-in line of a refused listing), `switches` (the
switches of its bare mode that Codex ignores) or `bare_mode` (a tool or an address of the program's that the user
accepted, or a consent that no longer counts). The kind is told
by the daemon, never read from the text; `warnings` stays an array of strings, so a client that
knows no kinds keeps working. The window says the `sign_in` warnings under the composer's
pickers, and the others only where the providers are looked at (Settings, `flottille providers`).
`accounts` lists the provider's accounts on this machine (`docs/agents.md`, "Accounts"), the first one
first: its `name`, its `folder`, whether its sign-in file is there (`signed_in`, its presence only;
a link to nothing is none)
and whether it is the `active` one, which new sessions start on. The first one's folder is the one that
holds its sign-in file (`~/.local/share/opencode`). `shown` is the name
the user has it shown by (`provider.rename_account`), left out while it is shown by its own: `name` stays
what every method takes and every answer says. An account whose limits a session said has them as
`limits`, as the provider's below, active or not, and `limits_at`, when a session last said them, in
milliseconds since the epoch. Without `limits_at` they are not known yet: no session ran on it, or its provider
says none. With `limits_at` and no `limits`, every window has reset since, or the account has none.
`signing_in` is there, `true`, while a sign-in started from the window runs for an added account
(`signin.start`). `sign_in` is how the user signs in to one of them: `variable`, the variable that names its folder (`<variable>=<folder> <command>`; the first
account's needs none), `command`, the command to run in a terminal, and `then`, what follows it in a
sentence, empty when nothing does; `key_overrides`, whether a key in the environment (`login.api_key`)
signs every account in, whatever its folder holds, or, `false`, only serves what an account is not signed
in to. A daemon of 0.7.8 or before says neither `sign_in`, `shown`, `limits_at` nor the limits
of an account, and `null` for the accounts of a provider it knows a single one of.
`limits` lists the windows of the usage limits of its account (the active one), as the
last session on it said them (`docs/agents.md`, "The Codex bridge", "The Claude bridge"): `minutes`, how long the window is (`300`, `10080`;
`null` when not said), `used_percent`, the share used, and `resets_at`, when it resets in
milliseconds since the epoch (`null` when not said). A window whose reset has passed is left out.
`null` for a provider that gives none (only Codex's and Claude's are read), one that is not
enabled, and until a session said them, or since the user signed that
account in or out from Flottille. They are kept when the daemon stops; a window whose reset is not said is then
forgotten once its length has passed. `provider.limits_read` says they changed.
`images` says whether its agents take images in a prompt, as the last of them that started said
(`null` before one did): the window's composer says "takes no images" for a `false` before a start.
`login.api_key` is the name of the API key found set, never its value. `override` is the test
program standing for the provider (`docs/agents.md`, "For tests and development"). `models` is
`null` until the daemon read them from the provider's agent (as soon as it is enabled and ready, with
no prompt) or a session said them, and `efforts` of a model `null` until a
session had that model (Claude's say every model's: `[]` for one without); `name` is what the provider shows the model by; `description` is there
when the provider says what the model is for (200 characters at most; never on its own `default`); `default` is there, `true`,
on the model a new session takes when none is asked, once one said it: what the provider's
`default` stands for, else its first model listed, the model Flottille sets (`docs/agents.md`,
"The options"). A provider's own `default`
value that names the model it stands for (`_meta.jetbrains.air.recommendedValue` of the `model`
option) is an alias: it stays listed with `stands_for`, that model's id, and the model it stands
for is the `default` one, with the alias's `efforts`. A `default` whose `recommendedValue` is
itself runs a model no other value does: it is no alias, and is the `default` one, by its name (the
model its description names, never the adapter's "Default (recommended)"; the same when the
description names a model and no `recommendedValue` is given). `default_effort` is the effort a model runs
with when none is asked, once a new session none was set on said it by its name (Claude says it
as `default` only: never there for Claude). `models_outdated` is `true`
when they were said by another version of the program or with other API keys set: they are listed
as they were, but refuse no model and no effort until a session says them again.
`models_learning` is `true` while the daemon lists the provider's models
(`provider.models_learning`). `project` is there only when one is named; its `provider` is `null` when
none is enabled, its `model` `null` when the project names none. `judge` is the Auto judge the user
chose (`provider.set_judge`) or Flottille picked, its `model` `null` for the provider's default,
`"picked": true` while the user has not seen the notice of a judge Flottille picked, or `null` when
there is none. `new_session` is what the user chose for new sessions to start on
(`provider.set_new_session`), `{"provider", "model"?, "effort"?}`, `model` and `effort` left out for
the provider's to propose, or `null` when none is chosen. `new_session_mode` is the mode a session
the user starts is in (`provider.set_new_session_mode`): `"ask"`, `"auto"` or `"full"`, `"auto"`
when the user chose none. `new_session_title_rule` is how the user wants sessions titled
(`provider.set_new_session_title_rule`, else all machines' value), `null` when neither says one. `environments_open` is `true`, and there only then, on
a machine whose confined commands can read the environment of the user's other programs (macOS,
`docs/vault.md`, "The sandbox of macOS"): the window says it under Ask and Auto. `not-found` when the project
does not exist; `invalid-config` when `providers.toml` cannot be read (the sentence names the key
at fault).

### `provider.enable`, `provider.disable`

`{"name"}`. Enables or disables the provider in `providers.toml` (`docs/agents.md`, "Providers"):
`{"name", "enabled"}`. The daemon sets `enabled` under the provider's table and keeps the rest of
the file as it is, its comments included; it makes the file, or the table, when there is none.
The file is written in place: a temporary file beside it is renamed over it, so that a reader
never sees half of one; a `providers.toml` that is a symbolic link stays one (its target is
written), its mode is kept, and no temporary file stays when the write fails.
When this changes the file it emits `provider.changed` (`docs/events.md`); asking for what the file
already says changes nothing and emits nothing. When the file was written but its event could not
be sent, the change happened all the same: the answer says so in `warning`, a sentence, and the
command line prints it. Disabling a provider stops no agent: those running
on it go on, and each fails at the next start of its process, saying why (`agent.failed`).
`not-found` when there is no provider of that name (the sentence names the providers);
`invalid-config` when `providers.toml` cannot be read (the sentence names the key at fault), and
the file is then left as it is.

### `provider.check`

`{"name"}`. Makes the start check of OpenCode or of Codex again (`docs/agents.md`, "The start check"), whatever the
last one found: the window's **Check again**. It answers `{"name", "checking": true}` at once; the end
is said by `provider.checking` (`docs/events.md`), and `provider.list` then says what was found.
`not-found` for an unknown provider; `refused` for one that has no start check, or that cannot run
for another reason (not enabled, not on `PATH`), with the sentence that says it.

### `provider.set_new_session`

`{"provider", "model"?, "effort"?}`. Chooses the provider, model and effort a new session starts on
(`docs/agents.md`, "Providers"); `provider` `null` (or left out) chooses none, and new sessions
follow what the provider proposes again. A model or an effort left out or empty is the
provider's to propose; once the provider's models are known, a model given without its date
suffix is written as the listed id. The daemon writes `[new_session]` in `providers.toml`, or
removes it, keeping the rest of the file as `provider.enable` keeps it, and answers
`{"new_session"}`, as `provider.list` gives it. When this changes the file it emits
`provider.new_session_changed` (`docs/events.md`). `not-found` when there is no provider of that
name; `invalid-config` when `providers.toml` cannot be read. The user's door alone reaches it: no
tool of an agent chooses it.

### `provider.set_new_session_mode`

`{"mode"}`, `"ask"`, `"auto"` or `"full"`. Chooses the mode a session the user starts is in
(`agent.start`, when it names none: the window's composer always names one, which it shows before
the first message; `flottille agent start --mode` names its own). The daemon writes
`new_session_mode` in `providers.toml`, or removes it for `"auto"`, which is what a file that says
nothing means, keeping the rest of the file as `provider.enable` keeps it, and answers
`{"new_session_mode"}`, as `provider.list` gives it. A session an agent starts, and a child, are not
affected: they keep the rules of `docs/design.md` §7.1. When this changes the file it emits
`provider.new_session_mode_changed` (`docs/events.md`). `invalid-params` when the word is none of
the three; `invalid-config` when `providers.toml` cannot be read. The user's door alone reaches
it: no tool of an agent chooses it.

### `provider.set_new_session_title_rule`

`{"title_rule"}`. Says how sessions are titled, in the user's words, for every project that has no
`title_rule` of its own (`docs/tools.md`, "The session's title"): one line, at most 500
characters, an empty text for none. The daemon writes `new_session_title_rule` in
`providers.toml`, or removes it for none, keeping the rest of the file as `provider.enable` keeps
it, and answers `{"new_session_title_rule", "from"}`: the rule new sessions follow now, as
`provider.list` gives it, and where it comes from, `"own"` (this machine's), `"all"` (all
machines', when this machine's was emptied under it) or `null` for none. It
reaches the roots created after it, frozen in their instructions, and the `agent_launch` guides
given after it. When this changes the file it emits `provider.new_session_title_rule_changed`
(`docs/events.md`). `refused` for a rule on several lines or too long; `invalid-config` when
`providers.toml` cannot be read. The user's door alone reaches it: no tool of an agent writes it.

### `provider.add_account`, `provider.remove_account`, `provider.set_account`

`{"provider", "name", "folder"}`, `{"provider", "name"}`, `{"provider", "name"}`. Adds an account of
the provider's program (its name and the full path of the folder it keeps its sign-in in), removes
one, or chooses the active one, which new sessions start on (`docs/agents.md`, "Accounts"). The folder
of an account added is made, for the user alone, when it is not there. The
daemon writes `[[<provider>.accounts]]` and `account` under the provider's table in `providers.toml`, keeping the
rest of the file as `provider.enable` keeps it, and answers `{"accounts"}`, as `provider.list`
gives them. Removing the active account makes the first one active again; a session running on
an account keeps it, whatever becomes of it, and the bots that name none follow the active one:
`bots` of the answer says how many are to change. When this changes the file it emits
`provider.accounts_changed` (`docs/events.md`). `refused` for a name that is empty or taken (`Default` is the first one's), a folder that is
not a full path (`~/…` is the daemon's home), that another account has, of any
provider, or that is in or holds a
project, a project's workspaces, a workspace or one of Flottille's own folders (a folder is kept
where it leads, every link followed), the removal of the first account, and the removal of an
account a live agent or a bot runs on (the sentence names them); a removed account's folder is kept under
`removed_folders` and still guarded; `not-found` for an account of no such name;
`invalid-config` when `providers.toml` cannot be read. The user's door alone reaches them: no
tool of an agent sees or chooses an account.

### `provider.rename_account`

`{"provider", "name", "shown"}`. Has the account `name` shown by `shown` on this machine (`docs/agents.md`,
"Accounts"), by its own name again when `shown` is empty or is that name: `{"accounts"}`, as `provider.list`
gives them. `name` stays its key: agents, bots, usage and the other machines know the account by it, and
no method takes the shown one. It is kept in the daemon's store, not in `providers.toml`, and goes with
the account. When it changes, `provider.accounts_changed` is emitted. `refused` for a name of several lines, and
for one that another account of the provider has or is shown by, whatever the case (`Default` and `First
account` are the first one's until it is given another); an account is not added under a name another is
shown by either. `not-found` for a provider or an account that is not there. The user's door alone
reaches it.

### `provider.set_judge`

`{"provider", "model"?}`, or `{"pick": true}`. Chooses the Auto judge (`docs/design.md` §7.1): the provider whose agent
judges the calls to judge of sessions in Auto, and its model (the provider's default when left
out or empty; once the provider's models are known, one given without its date suffix is written as the
listed id, `docs/agents.md`, "Providers"); `provider` `null` chooses none, and Auto then asks the user as Ask does. The daemon
writes `[judge]` in `providers.toml` (`provider`, `model`), or `judge = "none"` for none, so that
no judge is ever picked for a user who chose none. `{"pick": true}` (the window's switch turned
on) chooses the judge Flottille picks for a user who never chose, not marked `picked`, or else the
first provider enabled, installed and signed in on its default model; `unavailable` when none is.
The rest of the file is
kept as `provider.enable` keeps it, and answers `{"judge"}`, as `provider.list` gives it. When this
changes the file it emits `provider.judge_changed`. `not-found` when there is no provider of that
name; `invalid-config` when `providers.toml` cannot be read. The provider is checked when it
judges: one not enabled or not ready makes each judgement fail, which asks the user. The user's
door alone reaches it: no tool of an agent chooses the judge.

When `providers.toml` says nothing of the judge (no `[judge]`, no `judge = "none"`), the daemon
picks one, at its start and at the first call to judge after a provider became ready: the
smallest model of the first provider, in Flottille's order, that is enabled, installed (its program
on `PATH`) and signed in where Flottille can see it, among those whose smallest model Flottille
knows (`providers::SMALLEST`: Claude's `haiku`). It writes `[judge]` once, with `picked = true`
and a comment that says so, and emits `provider.judge_changed`. Until `judge = "none"` existed,
choosing no judge removed `[judge]`: when the last `provider.judge_changed` in the store names no
judge, the daemon writes `judge = "none"` and picks nothing. When it names one (the user's, or one
picked), a `[judge]` removed by hand is no choice of none: a judge is picked again.

### `provider.judge_noticed`

`{}`. The user saw the notice of the judge Flottille picked: the daemon removes `picked` from
`[judge]`, which stays the user's judge, and emits `provider.judge_changed`. Answers `{}`; nothing
changes when the judge was not picked.

### The sign-in methods

A program's own sign-in, started from the window (`docs/agents.md`, "Signing in"): the agents'
programs (`claude`, `opencode`, `codex`) and the forges' and trackers' (`gh`, `glab`, `acli`,
`bkt`). Flottille provides no login of its own and never reads a credential: of a status it reads
the exit code and the account's name, of a sign-in the address to open and the one-time code,
which only the answers of these methods hold (never an event, the store or a log). The list is a
`read`; every other method is the user's (`drive`), refused to a `viewer`, and no tool of an agent
reaches them. A method that names no program Flottille signs in is `not-found`.

Every step takes `account`, the name of an account the user added of an agent's program (`docs/agents.md`,
"Accounts"): the program's own command then runs on that account's folder, and the account is signed in
once its sign-in file is there, which is never opened. Left out, or `Default`, it is the first account. A
sign-in of each account runs apart from the others'. The answers and `signin.changed` name the `account` when it is
an added one. `not-found` for one this machine has not; `invalid-params` for a forge's or a tracker's
program, and from a daemon of before, which knows no `account` and signs nothing in.

#### `signin.list`

`{"checked"?, "program"?}`. Every program, the agents first in the providers' order, then the
forges and trackers (`gh`, `acli`, `bkt`, `glab`), always in that order, whatever the registered
projects use: `{"programs": [{"program", "title", "kind", "host", "found", "path", "version",
"signed_in", "account", "problem", "checking", "can_sign_in", "line", "sign_out_line",
"running", "needed_by"}]}`. With `"checked": false` no check runs: each row says what is known without one
(`found`, `host`, `can_sign_in`, `running`) and `"checking": true`, and the caller asks each
check alone with `"program"`, which answers that one row, checked (`checking` false). The window
does so, so that a row says it is being checked until its own result arrives, and no row waits for
another. `problem` is why a forge's or a tracker's check could not be made: the command line's first
error line, masked, or `no answer in N s` (`signed_in` is `null` then, and a sign-in is never
offered: `docs/forges.md`, "The programs it needs"), else `null`.
A program that could not be looked for, since a folder of the `PATH` does not answer, is `found` with
no `path`, its `problem` starting with `no answer in`: it is never said not installed.
`kind` is `agent` or `forge`; `host` the one a forge program is checked for (the first a project
names, else `github.com`, `gitlab.com` or `bitbucket.org`; the Jira site for `acli`, `null` when no
project names one), `null` for an agent. `signed_in` is what the program's own status says
(`null` when it is not installed or could not say, `problem` saying why for the forges), `account` the account's name it says (`gh`'s
login, Claude's email), masked to its first letter and its domain's (`o***`, `s***@e***`), else
`null`. `can_sign_in` is `true` when Flottille can run its
sign-in here; `line` is the line to type in a terminal on that machine when it cannot
(`opencode auth login`, a Bitbucket Data Center server's `--web-token`), and `sign_out_line` the
same for its sign-out. `running` is `true` while a sign-in of it runs, on its first account.
`needed_by` says who needs the program, here or not, signed in or not: `{"projects": ["shop"], "bots": [{"id",
"name"}]}`. A project needs the programs of its repositories' forges and of its tracker, and of the provider
its file names; a bot, that of the provider it runs on and those of the sessions and the helpers it
launches. Both are empty when nobody does. One list runs at a time:
the callers that ask meanwhile, or within 2 s, are given the same answer, unless a sign-in changed
since.

#### `signin.start`

`{"program", "account"?}`. Starts the program's own sign-in on this machine, without a shell, one at a time
for each program and account (a second start answers the one that runs), and answers once the program said
the address to open and, for a device flow, the code (20 s at most), or ended: `{"program",
"host", "running", "address", "code", "asks_code", "shows_code"}`. A sign-in is bound to the caller that
started it, as `connection.login` is: the device that signed the request, or this machine's own
clients. Only that caller is answered its address and its code, and gives it a code or cancels it;
another one is `refused` with `a sign-in of <program> runs, started from <machine>`, without them.
The address is the first the program prints, without the user and password it may hold, and
masked. `asks_code` is `true` while the program waits
for a code the browser shows, to give with `signin.code`. `shows_code` is `true` for a device
flow, which prints a one-time code to enter in the browser; the code is read only when it looks
like one (groups of capital letters and digits joined by dashes, `ABCD-1234`), and a flow that
shows one but whose code was not found answers `code` null: never another word of its output.
Its end is `signin.changed`
(`docs/events.md`); it is cut after 15 minutes. `refused` when the program is not installed or
signs in only in a terminal (the sentence names the line to type).

#### `signin.code`

`{"program", "account"?, "code"}`. Writes the code the user pasted, one line, to the input of the program's
sign-in, once, and closes that input: `{"program"}`. The code is not kept. `refused` when the
program is not signing in, asks for no code, was given its code already, or was started by another
caller.

#### `signin.cancel`

`{"program", "account"?}`. Stops the sign-in, its whole process group: `{"program"}`, then `signin.changed`
with `cancelled`. `refused` when it is not signing in, or was started by another caller.

#### `signin.sign_out`

`{"program", "account"?}`. Runs the program's own sign-out (30 s at most) and answers what its status says
then: `{"program", "host", "signed_in"}`, and `signin.changed` with `signed_out`. `unavailable`
when the program still says it is signed in; `refused` when it is not installed or signs out only
in a terminal.

### `inbox.list`

`{"after"?, "limit"?}`. What the root agents sent to the user: `{"entries": [...]}`, oldest first.
An entry is `{"seq", "at", "kind", "agent", "project", "workspace", "text"}`, made from an event of
a root agent (`docs/events.md`): `report` (`agent.reported`, `text` its report), `question`
(`agent.asked` to the user, `text` the ask as one text, its questions numbered, and `questions`
each of them with its options, as `agent.asked` has them), `failure` (`agent.failed`, `text` its reason) or
`paused` (`session.following_paused`: two sessions talk to each other without the user, `text` says
which and how to resume; `agent` is the followed session) or `vault` (`vault.asked`, `text` the
entry, its project and the agent's reason) or `unchecked` (`run.agent_folders_unchecked`: a run of
the agent, a child's too, ended in a place too large for the daemon to check all its agent folders
after it, `text` says which and where) or `put_back` (`run.agent_folders_put_back`: the put-back
of a run's place, a child's too, put back or could not put back what was written in its agent
folders, `text` says which and where they are kept) or `dropped` (`remote.delivery_dropped`: a
message kept for another machine was dropped, `text` says for whom and why; `agent`, `project` and
`workspace` `null`). The daemon's own `unchecked` and `put_back`
come with `agent` and `workspace` `null` when no agent of the store ran it. A pause that resumed since is `"resolved": true`, its
`text` ending `It has resumed since.`; a request for a vault entry the user answered is
`"resolved": true` too.
A child's own go to its parent and are not here. Without `after`, the last `limit` entries (50 by
default); with it, the first `limit` entries numbered after it. Nothing is marked read: the inbox
is a view of the stored events.

The inbox stays as it is, for the agents' use: a view of the stored events, in which nothing is
marked read. The user's own list, read and unread, is the notification centre (`notifications.list`).

### `notifications.list`

`{"after"?, "limit"?, "unread"?, "cursor"?}`. The notification centre: one list of what the daemon tells the
user, kept in its store, which every client reads and marks (the window, the command line,
the phone). `{"notifications": [...], "unread": {"needs_you", "new"}, "more"}`, oldest
first: of the `limit`, those that fit in one answer ("What one answer holds"), the first after
`after`, else the newest, `more` saying that some were left out.
A notification is:

```json
{
  "id": 12,
  "at": 1792843730808,
  "kind": "request",
  "session": "3f9a1c0b7d2e",
  "project": "app",
  "workspace": "login",
  "title": "Request #3 waits for you",
  "excerpt": "Read .env",
  "read_at": null,
  "resolved": false,
  "needs_you": true,
  "request": 3,
  "words": "a1b2c3",
  "deed": {"title": "Read “.env”?", "does": "The agent sees what is there. Nothing is changed.\n.env"},
  "whole": "The agent sees what is there. Nothing is changed.\n.env\nit reads a file that holds secrets",
  "offers": {"allow": true, "deny": true, "button": "Let it read"}
}
```

`id` is the store's, never given twice, and what `after` reads on from. `session` is the root agent
of the session it belongs to (`null` for what is no session's: a message dropped, an extension's
word); `project` and `workspace` are its place. `title` says why it is there and `excerpt` says what
about, one line of 120 characters at most, masked like every stored text, and never a whole call's
arguments. `read_at` is when it was read, `null` while unread; `resolved` is `true` once what it
waits for was answered, wherever it was answered, and resolving reads it. `needs_you` is `true` for
the kinds that wait for the user's answer (`request`, `question`, `vault`), `false` for the kinds
that tell: the daemon says it, so no client keeps a list of kinds. `request` is the number of the
request a `request` row is about, absent on every other row, and `words` those of that request while
it waits, which an Allow given from the row gives back: what a client answers from the row (the
phone's Allow), never another request of the same session; `deed` is the title of its
card ("A request's deed"), and its effect over the start of its call, in whose words it rings on every machine, absent from a request of before;
`whole` is that effect, its call and why it was held,
when they can be said uncut; on a `question` row, the question and what its choices are described
by, so. `question` is the number of the question a `question` row is about
(`questions[].seq` of `agent.tree`), absent on every other row: an answer from the row is
`agent.answer` with it and the row's `session`. `link` is an `incident` row's incident page, absent
on every other row: what a client opens with the system's handler. `event` is the number of the
event a `told` row is (a bot's message), absent on every other row: where a client shows it in the
bot's conversation.

`offers`, while the row is not resolved, is what may be answered from a notification of it, decided
here once for every client (`docs/design.md`, §11): a client draws it and works nothing out. What is
not offered is absent, and `{}` is only opened:

- `allow` and `deny`: a request's (`approval.approve` with `words`, `approval.deny`). `allow` only
  with `whole`, which the client then shows: what is allowed is what is read.
  `button` is the word of Allow, the action its card names (`Put it online`), absent from a request
  of before; Deny is said `No`.
- `choices`: a question's, each a button by its label, which answers it (`agent.answer`,
  `{"choices": [label]}`): one question alone with one choice to make, at most four of at most 24
  characters, none named as a button of Flottille's, and only with `whole`, which the client shows.
- `written`: `{"label", "placeholder"}`, the user's own words are taken, in a field of that button
  (`Answer`, `Reply`) which says that while it is empty (`Your answer`, `Message Ada`): a
  question's answer (`agent.answer`, `{"text"}`), or a message to the bot a `told` row is of
  (`bot.send`), after which the row is read (`notifications.read`).

| `kind` | Title | Excerpt | Resolved when |
|---|---|---|---|
| `request` | `Request #3 waits for you` | what is asked (`Read .env`, `Run npm test`) | the request is decided or cancelled (`approval.decided`, `approval.cancelled`), by the window, the command line or an agent that holds it |
| `question` | `Asks you a question` | the first line of the first question, as plain text, ending with "…" when there is more | the user answered it from its card, taken by the root or not (it waits again once the answer is taken back, `delivery.withdrawn`); the root took its answer: the card's, a message written with the card in front, or what a bot passed on (`agent.answered`), or its session was replaced (but for a bot's compaction), resumed or ended |
| `vault` | `Asks you for a vault entry` | the entry's name | the ask is answered (`vault.ask_answered`), or is one with its agent's request (`vault.ask_joined` with `request`), which has a row of its own |
| `report` | `Reported` | the start of its report, as plain text | never: it tells |
| `told` | `Tells you` | the start of the bot's message, as plain text: Markdown reduced to its words (no emphasis marks, backticks, list markers nor code fences), the whitespace folded, cut at a word; read as it is kept when the bot's page is in front in a focused window that had an input in the last two minutes | never: it tells |
| `failure` | `Failed` | its reason | never |
| `failure` | `The workspace login is not removed` | why its removal, which went on after its answer, did not finish (`workspace.removal_failed`) | never |
| `failure` | `The folder of app is kept, its launch did not start` | what was found in the folder, and its path (`project.folder_kept`) | never |
| `failure` | `The folder of app is not deleted yet, its launch did not start` | what it waits for, its disk or a look that failed (`project.folder_kept` with `why`) | never |
| `pull_request`, `ticket` | what the session did: `Opened a pull request`, `Commented on a ticket`… | the title, or the start of the text posted | never |
| `paused` | `A session stopped waking` | | the pause resumed (`session.following_resumed`) |
| `unchecked`, `put_back` | what the daemon says of a run's agent folders | where it ran | never |
| `dropped` | `A message for another machine was dropped` | for whom and why | never |
| `dropped` | `An agent on another machine keeps its mode` | which, the mode and why (`remote.mode_waiting`) | it took its tree's mode, ended, or its machine was removed (`remote.mode_settled`) |
| `limit` | `GitHub's limit is reached until 22:40` | that what was read last is shown | nothing waits any more (`forge.limit_over`); one that comes back within the hour is waiting and unread again |
| `usage_limit` | `Claude's usage limit is reached, it resets Sunday 27 December, 13:00` | what its sessions do then; `resets_at`, the reset (ms) while it is known, for the client to say in its user's zone | the limit is over (`provider.limit_over`) |
| `incident` | `Atlassian reports an incident` | its name and since when | the status page no longer lists it (`incident.resolved`) |
| an extension's (its name: `connections`) | `From connections` | what the extension says | never: it tells, and counts with the new ones, no event of the extension saying it is over |

The reports, questions and failures of a child go to its parent and are not here, as in the inbox.
Every kind of the inbox and every one the window's bell rang before is a notification. A row is
kept 30 days, or the newest 1,000, whichever is less, a row read leaving once it is a day old, unless it still waits for an answer (what
it told stays where it was told), and is made once for what it is about: the
events read twice change nothing. The centre starts with the events that come after it: what was
told before the daemon kept it is in the inbox, not in rows, but what still waited for the user at
the upgrade (a request held for them, a vault entry asked for, a root's unanswered question) is a
row from the first keep. One keep runs at a time, and its cursor into the events only moves
forward; a row the store failed to write is tried again at the next keep. Without `after`, the last `limit` (100
by default); with it, the first `limit` numbered after it; `unread` leaves out the rows read. The
`unread` count of the answer is of all unread rows: those that need the user, and the others.

### `notifications.read`

`{"ids": [...]}`, `{"session": "<root>"}` or `{"all": true}`: exactly one of the three. Marks those
notifications read (what is read already keeps the time it was read) and answers `{"read": [ids]}`,
the numbers that changed. The window marks a session's notifications read when the user opens the
session, and those a toast alone says once it said them; what arrives in the session already open stays unread, the window being
perhaps open with nobody looking. Reading a request does not answer it: it stays `resolved:
false` until it is decided. Every change is told by the event `notifications.changed`
(`docs/events.md`), so that every client follows.

### `notifications.status`

No params. What the daemon says of the desktop and of the window (#1002):
`{"desktop": {"shows", "why", "sound"}, "window": {"focused", "session", "active"} | null,
"elsewhere": [{"machine", "session"}], "at": "<machine>" | null}`. `shows` is `false` when the desktop shows none of
Flottille's notifications (no session bus, or no notification server on it), and `why` says it (`no
notification server answers on the session bus (…)`), which Settings words as "This desktop shows no
notifications"; `sound` says why no sound is played (no sound server), `null` while there is one.
`window` is the presence the daemon has: a focused window's, else any window's, `null` when no
window is connected; `active` says whether a window of this machine had an input in the last two
minutes: a focused page with none is not in sight. `elsewhere` lists this machine's sessions and
bots whose page is in front in a focused window of another of the user's machines, as that machine
says over the link (#2128, `docs/remote.md`, `in_front`): they are in sight as those of a window
here. `at` names the machine whose window had the last input, as this one knows it, where what rings
rings (#2332, `docs/design.md`, §11); `null` when none is known, or with remote off.

### `notifications.settings`

No params. What rings, and when (#1003; `docs/design.md`, §10 and §11), as `notifications.toml` of
the configuration folder says it, the defaults for what it does not:

```json
{"kinds": {"request": "ring", "question": "ring", "told": "ring", "report": "ring", "failure": "ring",
           "pull_request": "centre", "ticket": "centre", "paused": "centre", "vault": "centre",
           "daemon": "centre", "routine": "centre", "incident": "centre"},
 "sound": {"on": true, "volume": 100, "choice": "default", "own": {"request": "bell"},
           "kinds": {"request": true, "report": false}, "desktop": true},
 "quiet": {"on": false, "from": "22:00", "to": "08:00",
           "days": ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]},
 "do_not_disturb": {"on": false, "until": null},
 "projects": {"app": {"report": "centre"}},
 "muted": false}
```

Each kind is **`ring`** (kept in the centre, and rings: the desktop's notification or the window's
toast, and a sound), **`centre`** (kept in the centre, nothing more) or **`off`** (not kept at
all). The kinds are the notification centre's, `daemon` being what the daemon says of a run's
agent folders and of a dropped message, and `told`, a bot's message, which does as `report` does
until something is chosen for it alone. A kind that waits for the user (`request`, `question`,
`vault`) is never `off`: only its ringing can be lowered to `centre`. `sound.kinds` says for every
kind whether it rings with its sound; `sound.volume` is from 0 to 100. `sound.choice` is the sound
of every kind: `default`, with which each kind has its own sound (`message` for a bot's message,
`question`, `double-tap` for a request, `ping` for a vault ask, `complete` for a report, `error`
for a failure; `docs/design.md`, §11), one sound for all of them, `desktop` (the desktop's own) or
`none`. The sounds are `message`, `soft`, `toast`, `ping`, `instant`, `letter`, `question`,
`double-tap`, `dutdut`, `bell`, `marimba`, `pop`, `vibraphone`, `triad`, `complete`, `plugged-in`,
`going-up`, `bright`, `chime`, `error`, `warning`, `battery-low`, `going-down` and `celesta`.
`sound.own` holds only the kinds that have another (one sound or
`desktop`, never `default`, nor `none`: `sound.kinds` says it). `sound.desktop` says whether the desktop has a sound of
its own to play (its server says `sound`). These two are kept in `notification-sounds.toml`, where a
sound this version does not know (a family of before, a sound that is no more) is the default. `quiet` is a daily range on
the user's clock, `days` the days it starts on (Friday's `22:00`–`08:00` ends on Saturday
morning). `do_not_disturb.on` is `true` while it holds: until turned off, or until `until`
(milliseconds since the epoch), after which it is `false` with nobody turning it off. `projects`
holds only what a project sets itself, which wins over `kinds`. `muted` is `true` inside the quiet
hours and while Do not disturb holds: nothing rings, everything goes to the centre. A file that
cannot be read (a syntax error, a request set to `off`) answers `invalid-config` with the file and
the key, and the daemon follows the defaults until it is fixed; its log says why, once for each
reason. A project's own levels are `[projects.<name>.kinds]` in the file; `project.remove` takes them out.
The project is its name (there is no rename), so a project whose file is renamed by hand is a new
one, and its old levels stay under the old name until it is removed or the file is edited. What
the quiet hours or Do not disturb held (the `N` of `N new while quiet`) is kept in the store, so
the daemon restarting forgets none of it.

### `notifications.set_settings`

What changes, each key optional, at least one given: `{"kinds": {"<kind>": "ring" | "centre" | "off"
| "default"}, "sound": {"on", "volume", "choice", "kinds": {"<kind>": true | false}, "own":
{"<kind>": "<sound>" | "default"}, "preview"}, "quiet": {"on", "from", "to", "days"},
"do_not_disturb": {"on", "until"}}`, and `"project": "<name>"` with `kinds` alone to set that
project's own levels (`default` removes its own, so that it follows the defaults again).
`sound.preview: true` plays once, at the volume set, what the request chose (a kind's own, else
`choice`, a family by its `notification`, or by
its sound for a kind set back to `default`), even while nothing rings. `do_not_disturb` with `on: true` holds until turned off, or
until `until`; with `on: false` it ends. Everything is checked before anything is written: an
unknown kind, a level, a sound, a volume past 100, a time that is not `HH:MM`, a range from and to
the same time, a day that is not `mon` … `sun`, an unknown project, and `off` for a request, a
question or a vault ask are `invalid-params` and nothing is kept. Answers what
`notifications.settings` answers, and says `notifications.settings_changed` (`docs/events.md`). No
tool of an agent reaches these methods, and no proposal path: what rings is the user's alone.

### `notifications.unshown`

`{"id", "machine"?}`. The window could not draw the toast of a notification the daemon rang in it
(`notification.rang`, whose `machine` is given back when it names one): it lost the focus before the toast came. Answers `{}` at once; the desktop
then shows that notification, as if no window had been focused, with no second sound. Nothing is
done for a notification answered or read meanwhile, or already shown by the desktop. Only a client
of this machine (`local`).

### `presence.set`

`{"focused", "session"?}`. A window tells the daemon its presence: whether it is the window the
user is in, and the session its page shows (its root agent's id, `<id>@<machine>` for one of another
machine, which this daemon tells that machine; none for another page). Answers `{}`. The presence
belongs to **the connection that tells it** and goes with it: a window that closes, or dies, is no
longer there, and the daemon counts the user as away. A window that shows two
pages, a session over its bot's, tells the second on a connection of its own. The window says it again on any change, and
every 30 seconds, so that a daemon that started again is told; a focus not said again for 75 seconds
(a window that hangs) counts as away. A client says it is focused once it follows the events
(`events.watch`), which is how it hears of what to draw. Only a client of this machine (`local`). With a focused window
the daemon sends no system notification: it says `notification.rang` (`docs/events.md`) and the
window draws a toast; for the session the window shows, it rings nothing (`docs/design.md`, §11).

### The bot methods

A bot (`docs/bots.md`): someone the user talks to, its own object and not a session. A bot in a
result:

```json
{"id": "3f9a1c2b7d04", "name": "Ada", "role": "", "look": {"colour": "#4f8cf7"},
 "mode": "ask", "models": {"sessions": null, "helpers": null},
 "scope": ["app", "site"], "machine": null, "default": false, "stale_days": 3,
 "show_work": false, "ceiling": 120000, "apart": false, "account": null, "state": "at_rest", "created_at": 1794900000000, "updated_at": 1794900000000}
```

- `scope`: the projects the bot covers, its leave (`docs/bots.md`, "Its scope"): `"all"`, which
  follows the projects as they are registered, or their names, one at least, none forced; a bot
  has no project of its own.
- `stale_days`: the days after which an open task of the bot's that has not moved wakes it, and
  again at each such period (`docs/bots.md`, "Tasks that do not move"); 3 until set.
- `show_work`: whether its page shows its work beside what it tells the user (`docs/bots.md`,
  "What the user sees"); `false` until set.
- `ceiling`: the size of its context, in tokens, past which it compacts at rest, whatever its
  window (`docs/bots.md`, "Its compaction"); 120000 until set.
- `apart`: whether it is set apart from the user's other bots (`docs/bots.md`, "Bots between
  them"): it writes to none and takes no message of theirs; `false` until set.
- `account`: the account of its provider it runs on, by its name; `null` for the active one, which it
  follows (`docs/bots.md`, "Its account"). `bot.show` alone adds `accounts`, those its machine has:
  `[{"name", "folder", "signed_in", "active", "here", "used"}]`, `used` the percentage of its most
  used window (`null` until a session on it said it), `here` `false` for the one chosen when the
  machine no longer has it; empty while there is nothing to choose. An older machine says neither.

- `models`: `{"bot", "sessions", "helpers", "bot_provider", "sessions_provider", "helpers_provider",
  "bot_effort"?, "sessions_effort"?, "helpers_effort"?}` (`bot.create`). `bot_provider` is the
  provider it runs on, or goes to with its next turn; the two others are `null` for the bot's own. That
  the keys are there tells that a provider can be chosen here: an older machine says none.
  `sessions_models` and `helpers_models` are the models it may use for each (`docs/bots.md`, "The models
  it may use"), the usual one first, empty for any: `[{"provider", "model", "effort", "for"}]`, `provider`
  `null` for the bot's own, `for` what the model is for (`null` while the user wrote nothing, but in
  `bot.show`, which gives what its provider says of it when it says something). `bot.show` alone adds
  `cannot_run` to a line whose provider cannot run on its machine any more, why, as a clause: `bot.set` refuses to
  make it the usual one, and leaves it where it is. `helpers_as_sessions`: its helpers follow the list of its
  sessions, theirs being empty. `sessions`, `sessions_provider` and `sessions_effort` are the first
  line's, and so are the helpers', their sessions' while they follow them: all an older client knows. That `sessions_models` is there tells that a list
  can be given here.
- `look`: `{"colour": "#rrggbb"}`, `{"icon": {"name", "colour"}}` (an icon of the window's set on
  a colour of the palette below or any `#rrggbb`; `{"icon": "<name>"}`, with no colour, is still taken, on grey),
  `{"picture": true}`, the picture kept as a 128 px square PNG, read with `bot.show`, never given
  to an agent, or `{"face": {"head", "colour", "mouth"?, "eyes"?, "top"?, "mark"?, "temper"?}}`, a head of `squircle`, `dome`, `pill`, `circle`,
  `hexagon`, `tv`, `bean`, `egg`, `eared`, `cloud` in a colour of `grey`, `red`, `orange`,
  `yellow`, `green`, `teal`, `blue`, `purple` or any `#rrggbb` (`invalid-params` otherwise; a free
  colour is drawn in the shade of `docs/reference/face.md`, "A free colour"), which the window draws
  as a face following the bot's state (`docs/bots.md`, "Its face"). `eyes`, `top`, `mark` and
  `temper` are names of `flottille bot looks` (`docs/bots.md`, "Its look"): one that is not is
  `invalid-params`, with those that exist, unless the bot has it already; one left out of `bot.set`
  keeps what the bot has, or had when its look is no face now (`mouth` left out is none). So are
  `hair`, `hair_colour`, `beard`, `glasses`, `brows`, `lashes`, `spacing` and `outfit`, each there once
  it was chosen. A name of before is taken too, and drawn as the new one nearest to it. In `bot.set`
  a face without its `head` or its `colour` says a part of one: all it leaves out is kept, `mouth` too (`null` beside both keeps it);
  `invalid-params` for a bot that has no face. A client shows nothing for a name it does not
  know. Carried between machines as the others are.
- `state`: `working` (a turn runs), `at_rest`, or `offline` (its process died or failed, or its
  machine is off: it comes back by itself).
- `appearance`: the look as another program draws it, its kind first and nothing left to a
  default: `{"kind": "face", "head", "colour", "mouth", "eyes", "top", "mark", "temper"}` (`mouth` `true` or
  `false`; `round` eyes and `none` for a face that says nothing of the rest, and `temper` `null`: it is
  drawn with none, `calm` being what a look that is chosen gets), with each new piece the face has,
  `{"kind": "icon", "icon", "colour"}` (`colour` `null` for an icon kept before it had one),
  `{"kind": "colour", "colour": "#rrggbb"}` or `{"kind": "picture"}` (read with `bot.show`).
  Given for every bot listed, another machine's too, on or off; `null` for a look a newer machine
  has and this one does not know.
- `expression`: what the bot's face shows now, the first that holds of (`docs/bots.md`, "Its face";
  `flottille_core::bot::FaceMoment`): `offline` while its machine is off, `loading` while its process starts or its context
  is compacted, `asking` while something of its tree waits for the user, `error` after a turn that
  failed or with its account signed out, `blocked` at its usage limit, `busy` in its turn, `unread`
  while the user has not seen a message of it, `waiting` while a session it launched works, `asleep`
  after ten minutes at rest, else `awake`. The one answer every client shows, and computes none; a
  client shows a face it knows for a name it does not. A bot of another machine has the one its
  machine says, one of 0.7.3 or before `thinking` too (busy now); `null` for one of a machine of
  before 0.7, which says none: a client gives it by its state and what waits of it. Given
  whatever its look; `bot.state` says each change of it, and `bot.reaction` what its face plays
  over it (`done`, which is no expression of a state, and `error`).
- `unread_since`: when the newest message not seen came, whatever the expression (a bot that
  works says `busy` and the time of a message told in its turn, at once); `null` only when nothing
  is unread. Its `unread` face is tired ten minutes after. A face is `unread` because its
  expression says so, never because this is given.
- `last`: `{"text", "at"}`, the last thing the bot said to the user, a message (`tell`) or a question
  of its: its first words, plain, on one line, 120 characters at most, and when; `null` while it said
  nothing. Its line in a list says it. One of another machine has what that machine says, on or
  off; `null` for one of a machine of before 0.8, which says none.
- `machine`: null for a bot of this machine; the name of its machine for one another machine
  lists, which its methods go to, signed and carried as any request (`--machine`).
- `bot` in the parameters is a bot's id or its name.

There is no `bot.stop` and no `bot.start`: a bot is always on, and only `bot.remove` ends it. The
`agent.*` methods of a session's page (`agent.show`, `agent.image`, `agent.file`, `agent.read`,
`agent.messages`, `agent.page`, `agent.status`, `agent.cancel`, `agent.unqueue`, `agent.send_now`, `agent.answer`) read and answer
its conversation by the bot's id; the others answer `not-found`: a bot is no session.

#### `bot.create`

`{"name", "look", "role"?, "picture"?, "mode"?, "models"?, "scope"?, "default"?}` →
`{"bot"}`. `picture` is the picture of a `{"picture": true}` look, in base64. Its role is empty
when none is given, its scope all projects, its mode the one new sessions start in. It has no
project: its agent record runs in a folder of its own, `$XDG_DATA_HOME/flottille/bots/<id>/`, made
now and removed with it. `models` is `{"bot"?, "sessions"?, "helpers"?, "bot_effort"?,
"sessions_effort"?, "helpers_effort"?, "bot_provider"?, "sessions_provider"?, "helpers_provider"?,
"sessions_models"?, "helpers_models"?, "helpers_as_sessions"?}`: the model it runs on and the defaults of the sessions
and helpers it launches, each its provider's default when left out, the effort of each, the
model's own when left out, and the provider of each: `bot_provider` the one of new sessions when left
out, the two others the bot's own when left out or `null`. A provider named that cannot run
is `refused` with its reason, and so is a model it does not offer. `bot.set` takes the same, whole but for the providers. Its agent
record is made at once, at rest: no process runs until it has something to answer.

#### `bot.list`

`{"cursor"?}` → `{"bots": [...], "more", "cursor"?}`: this machine's bots, then those other machines listed, each with
its machine, `offline` while that machine is not linked; the first that fit in one answer ("What one
answer holds"). Each has `hidden` too, `true` or `false`: whether the machine that answers hides it
(`bot.hide`), whichever machine it runs on. `bot.hidden_changed` says each change of it; a bot in
another answer or an event has no `hidden`.

#### `bot.show`

`{"bot"}` → `{"bot"}`, with `picture` (base64 PNG) when its look is one, and `compacted_at`, when
it was last compacted (milliseconds since the epoch; `null` before its first compaction): its
conversation never shows it (`docs/bots.md`, "Its compaction"). `runs_on`: `{"provider", "model",
"effort"}`, what it runs on now, which what its `models` say may not be until its next turn; the model and the
effort `null` until a session said them. `accounts_by_provider`: what `accounts` says, for each provider by its
name. `worn`: the
`eyes`, `top`, `mark` and `temper` its face wears, and its new pieces, or takes again when its look is no face now; `null`
when it never had any. A daemon that says no `worn` takes no part of a face (`look`).

#### `bot.notebook`

`{"bot"}` → `{"bot": "<id>", "text"}`: its notebook (`docs/bots.md`, "Its notebook"), empty when it
wrote none. Read only: the bot writes it with its `notebook` tool, and no method writes it for the
user.

#### `bot.tasks`

`{"bot"}` → `{"bot": "<id>", "open": [task…], "history": [task…]}`: its tasks (`docs/bots.md`, "Its
tasks"), the open ones (`to_do`, `in_progress`, `waiting_for_you`) the oldest first, the history
(`done`, `dropped`) the latest first. A task is `{"id", "bot", "title", "state", "sessions",
"pulls", "tickets", "refs", "watches", "proof", "proof_file", "reason", "handoff", "waits_for",
"doing", "stuck_days", "created_at", "updated_at"}`; `proof` is what proves it done, a link or the words that say it (`logo.svg`, `Report of
«Login»`), and `proof_file` the file kept of one that is no link, `null` otherwise: `{"shown",
"name"}`, `shown` what `agent.file` serves it by and `name` its name (`docs/bots.md`, "Its tasks"); `pulls` and `tickets` are the pull requests and tickets it holds, as the bot gave
them, `refs` the same ready to be shown, each once whatever it was given by, its tickets first
(`{"kind": "pull" | "ticket", "said": "api #12", "key": "#12", "url"}`, `url` its page or `null`; a daemon
of before leaves it out), and `watches` the bot's subscriptions that belong to it (`{"id", "source",
"named", "project"?, "kind"?, "key"?}`, `named` as `subscriptions` says it; a watch of a pull
request or a ticket says what it follows, `kind` `pull` or `ticket` and its `key`, `#12`, `ABC-5`, which
the window opens; `docs/bots.md`, "Its tasks");
`handoff` is what the last session its bot stopped before its work was done left it, `null` when
none was asked (`{"session", "title", "state": "asked" | "written" | "none", "text"?, "why"?,
"at"}`, `docs/bots.md`, "A stopped task's handoff"); `waits_for`
is whom it waits for other than the user, `null` when nobody: `{"by": ["Maya"], "why": "review of #12",
"since"}`, as a session's `blocked` says it (`since` in milliseconds), the `state` staying `in_progress`, or
`waiting_for_you` when it waits for the user too; a daemon of before leaves it out; `doing` is what the
task is doing, when that is sure, `null` otherwise (`docs/bots.md`, "What it is doing"; "What the daemon
says in a sentence"), a daemon of before leaving it out: `{"code": "you"}`, `{"code": "someone", "by":
["Maya"], "why": "review of #12", "since"}`, `{"code": "session", "session": "<id>"}`, `{"code":
"checks", "pull": "#12", "ended": 3, "of": 4}` or `{"code": "review", "by": ["Maya"], "pull": "#12",
"since"}`, each with its `says` (`Waits for you`, `Waits for Maya · review of #12, since 29 December`,
`A session works on it`, `Waits for the checks, 3 of 4`); `stuck_days` is
the days it had not moved when its bot was last woken for it, while it still has not (`Stuck
6 days`), `null` otherwise (`docs/bots.md`, "Tasks that do not move"); each of its `sessions` is
`{"id", "title", "state", "needs_you", "machine", "project", "model", "pull_request", "ticket"}`,
drawn from what Flottille knows of it now: its agent's state (`starting`, `working`, `idle`,
`ended`, `failed`; a session of another machine in the same words, `machine` its name), or
`unknown` once no list has it; `needs_you` whether it waits for the user (a question to them, a
request held for them), as its own window says it; `model` the model it runs on by name
(`agent.list`'s `runs_on.model`); `pull_request` as its subject gives it (`agent.list`:
`{"key", "repository", "title", "state", "url", "checks"}`) and `ticket` the ticket its subject is
(`{"key", "url"}`), `null` when it has none. A session of another machine is drawn from the ghost
this machine keeps of it, as that machine's own tree says it. Read only: the bot makes and moves its
tasks with `bot_task`, and no method changes one for the user.

#### `bot.sessions`

`{"bot"}` → `{"bot", "counts", "sessions": […], "more"}`: every session of a bot of this machine
(`docs/bots.md`, "All its sessions"), those it launched or took for a task, on any machine, ended ones
included, in the order a client shows them.

```json
{"bot": "3f9a1c2b7d04",
 "counts": {"waiting_for_you": 0, "at_work": 1, "at_rest": 0, "done": 1},
 "sessions": [
   {"id": "7c1d2e3f4a5b", "title": "Fix the login redirect", "group": "at_work", "state": "working",
    "needs_you": false, "machine": null, "project": "atlas",
    "task": {"id": 12, "title": "Fix the login redirect"}, "at": 1799046000000},
   {"id": "0b9a8c7d6e5f", "title": "Names of the stations", "group": "done", "state": "ended",
    "needs_you": false, "machine": "server", "project": "atlas", "task": null, "at": 1798786800000}],
 "more": false}
```

- `group` is the part of the list it is in, and the list is in their order: `waiting_for_you` (a question
  or a held request of its waits for the user), `at_work` (a turn runs), `at_rest`, `done` (it ended or
  failed, `state` saying which). In each, the last `at` first. `counts` counts them all.
- `at` is its last exchange, or its end; for one of another machine that ended, when its bot last heard
  of it.
- `title` is the one every client shows (`shown_title`), the one it was launched with while nothing says its
  work, `""` when it has none either.
- `task` is the task it is for, an open one before one that is over, `null` for none.
- `machine` is the name of the other machine it runs on, `null` for this one. One its machine lists no
  more and never said ended is at rest, `state` `unknown`.
- The run of a routine is not listed (`routine.list` has it), unless it waits for the user.
- `more` says that the last ones were left out, more than one answer holds.

A daemon of before refuses it as an unknown method: a client then shows the sessions it knows of.

#### `bot.coming`

`{"bot"}` → `{"bot", "late": […], "wakes": […], "routines": […]}`: what is coming for a bot of this
machine, in two parts, each the next one first (`docs/bots.md`, "What is coming"), and before them what
came late, which it is at now.

```json
{"bot": "3f9a1c2b7d04",
 "late": [],
 "wakes": [{"wake": "sub-9e8d7c6b5a40", "first": "sub-9e8d7c6b5a40", "number": 1, "at": 1799652600000,
   "why": "the demo: read notes/demo.md"}],
 "routines": [{"routine": "8c1d2e3f4a5b", "name": "Reviews", "schedule": "every day 07:00",
   "at": 1799046000000, "machine": null}],
 "zone": {"name": "Europe/Paris", "offset": 3600}}
```

- `at` is when, in milliseconds: a routine's is its next run. One with none is not there.
- `wake` is its id, which `wake.change` and `wake.remove` take; `number` what the bot calls it by; `first`
  the id it was first set under, which it keeps as it is changed and `bot.date_set` names.
- `late` holds the wakes whose hour passed while nothing could wake the bot, as long as the turn that
  reads them runs: `{"wake", "at", "why"}`, `at` the hour it was for and `why` its first line.
- `machine` is the name of the other machine the routine runs on, `null` for this one.
- `zone` is whose clocks an hour given to `wake.add` is read on, the machine's: its name, `null` when it
  has none, and how far east of UTC it is now, in seconds.

#### `bot.past`

`{"bot"?, "source"?, "since"?, "until"?, "before"?, "limit"?}` → `{"past": [told…], "next"}`: what came
to a bot of this machine by itself and what came of it (`docs/bots.md`, "What came to it"), the last
first, for the last 30 days; every bot's when `bot` is left out. `source` is `{"kind", "project"?,
"name"?, "what"?}`, as an answer gives one, less what is not asked; `since` and `until`, in milliseconds
and `until` excluded, make a day of the client's own; `limit` is 50 at most, and when left out; `next`
is the `before` of the next page, `null` at the last.

```json
{"past": [{"id": "subscription-sub-9e8d7c6b5a40-1f2e", "bot": "3f9a1c2b7d04", "kind": "subscription",
  "at": 1799046000000, "read_at": 1799046002000,
  "things": [{"source": {"kind": "pull", "project": "app", "name": "api", "what": "12"},
    "line": "A comment by maya: Where are the headers?",
    "told_to": [{"agent": "3f9a1c2b7d04", "name": "Ada"}]}],
  "turn": {"id": 48211, "began_at": 1799046002000, "ended_at": 1799046031000,
    "did": [{"code": "wrote", "says": "Wrote to you"},
      {"code": "failed", "why": "limit", "message": "You've hit your weekly limit",
       "says": "Not answered: its account was at its limit"}]}}],
 "next": "1799046000000-4182"}
```

- One entry is one telling: `kind` is its delivery's (`subscription`, `announced`, `routine-ran`), `at`
  when it came, `read_at` when the bot read it, `null` while it waits. It may tell several `things`.
- A `source` is its `kind`, the `project` it is of, the `name` of what says it and `what` it is about
  there, each left out when there is none: `pull`, `ticket` and `run` (the repository as the item has it,
  none for Jira; the number or the key), `date` (`what` the wake's id), `program` (the program, its
  event), `routine` (its name, its id), and each kind of
  followed address ([`follows.md`](follows.md)): `calendar` (its name, the event as `follow.show` names it). A client leaves aside a kind it does not know.
- `line` is one line, 200 characters at most, masked. `told_to` is every agent of this machine told the
  same thing, by its id and its name (a session's title, or `null`), the bot itself included: within the
  hour before or after it.
- `turn` is the turn it went into last, `null` before that; `id` is the `seq` of its `agent.prompted`.
  Two entries of the same `id` went into the same turn. `ended_at` is `null` while it runs.
- `did` is all that turn did, each as "What the daemon says in a sentence" has it, always in this
  order: `wrote` (a `tell`, or a question to the user), `moved_date` (it set, moved or dropped a wake),
  `started_session`, `nothing` (alone, once it ended well), `failed`. `failed` has `why`: `limit`,
  `error` (its provider's, or its program's), `stopped` (Flottille or the machine stopped while it
  ran), `died` (its program did), `cancelled`, or the `stop_reason` of its `agent.turn_ended`; and
  `message`, the words of who failed it, `null` when there are none.
- What came before this was kept has one thing, whose `source` and `told_to` are `null` and whose `line`
  is the first line of the text the bot was given, and a `null` `turn`. No `source` asked finds it.

#### `bot.listens`

`{"bot"?}` → `{"listens": [listen…], "deaf"}`: what the bot listens to, every bot's of this machine
when it is left out, the oldest first (`docs/bots.md`, "What it listens to"). `deaf` is why this
machine hears nothing of its own (it has no session bus), `null` when it does or nobody asked yet;
what the user's other machines hear still comes. A listen is:

```json
{"id": 3, "bot": "3f9a1c2b7d04", "title": "Practice under 60", "program": "app.timer",
 "events": ["Finished"], "condition": {"field": "score", "is": "less", "value": 60},
 "only_when": "score < 60", "note": "Score is out of 100.", "paused": false,
 "made_at": 1794900000000,
 "last": [{"name": "Finished", "data": "{\"score\":78}", "value": "78", "at": 1795000200000,
   "machine": null, "held": "condition", "count": 1}],
 "too_many": null, "lost": null}
```

- `events` is `null` for all of them; `condition` and `only_when`, its words, `null` with none.
- `last`: its last three events, the newest first. `data` is their JSON as text, cut at 300
  characters, empty when the program sent none; `value` that of the condition's field, `null` when
  it is not there; `machine` the other machine it was announced on. `held` is why it woke nobody,
  `null` when it did: `condition`, `too_many` (told with the next wake), `offline` (the bot's agent
  failed: told once it is back). `count` is how many the row stands for: those of one name held by
  the limit are one row.
- `too_many`: `{"held_back", "since", "woken"}` while events were held back by the limit of 6 wakes
  an hour, less than an hour ago: how many, since when, and how often the bot was woken in the last
  hour.
- `lost`: `{"count", "since"}` while announcements of the program were lost less than an hour ago, too
  many at once or not of bugle's form: how many, any of which may be one it waits for, and since
  when.

#### `bot.listen_pause`, `bot.listen_resume`, `bot.listen_remove`

`{"listen": <id>}` → `{"listen"}`, as it is now, or as it was when removed; `not-found` when there is
none of that id. A paused one hears nothing, and what waited to be told is dropped, a wake the
bot has not read yet included; so it is of one removed. Only the bot
makes and changes one (`listen`). `bot_listen.changed` says each change.

#### `bot.send`

`{"bot", "message", "images"?, "texts"?, "files"?, "upload"?, "quotes"?}` → `{"bot", "after", "delivery"}`: the user's
message, delivered as a session's is; its process starts in its own folder. Its `quotes` are
`agent.send`'s, read, kept and drawn the same way (#2428). The window and the phone send the
passages in the words, each a block quote where its marker stood, to a machine that refuses the
message for `quotes` alone. The result has
`waits_for`, `"memory"`, only when the bot reads it once it has tidied its memory (`tidying` of
`agent.tree`), as that of `agent.answer` for a bot does: any other message or answer is taken at once, the step under way cut.

#### `bot.set`

`{"bot", "name"?, "role"?, "look"?, "picture"?, "mode"?, "models"?, "scope"?,
"stale_days"?, "show_work"?, "ceiling"?, "apart"?, "account"?, "default"?}` → `{"bot"}`. Only what is given changes. `stale_days` is 1 to 30
and `ceiling` 20000 at least (`invalid-params` otherwise). `default: true` unmarks the bot that was. A
new role is taken by its next turn, on the same conversation, and so is another model of its own.
Of `models`, a `bot_provider` left out or `null`, and a `sessions_provider` or a `helpers_provider`
left out, changes none: a client of 0.7.8 or before names none of them. A `sessions_models` or a
`helpers_models` given is the whole list, and says the usual model in the place of `sessions` or `helpers`; left out, the list stays, but for its first line
when `sessions` or `helpers` says another model (`null` empties it). `helpers_as_sessions` left out
stays, unless a list or another model is given for the helpers. A list with the same line twice, or a `for` of
more than one line or 200 characters, is `invalid-params`. Another `bot_provider` has it
change place as a session does (`docs/bots.md`, "Its provider"), its `account` the active one there unless
one is given. `scope` is `"all"` or a list of
one or more projects registered on one of the user's machines (one that is not is `not-found`, an
empty list `invalid-params`); the tools it brings (the forge or the tracker of a project it
covers) are given to its live process at once. `account` is the name of an account of the bot's
provider, or `null` for the active one: its agent goes on there in a new session, with its next turn,
at once when something waits (`docs/agents.md`, "A change of account"); `refused` for one its machine has not or
that is not signed in, and for a provider without accounts.

#### `bot.suggest_models`

`{"bot"?}` → `{"models": […], "without": […]}`: the models proposed for a list of the bot, or of one that is
not made yet when none is named (`docs/bots.md`, "The models proposed for it"). It changes nothing: `bot.set`
takes what the user keeps.

```json
{"models": [
   {"provider": "claude", "model": "opus", "effort": null, "for": "Most of the work"},
   {"provider": "claude", "model": "haiku", "effort": null, "for": "Small, clear tasks"}],
 "without": [{"provider": "codex", "why": "signed_out"}]}
```

- `models`: three at most, the usual one first, each as a line of `sessions_models`. Empty when the main
  program gives none.
- `without`: the programs turned on, and the bot's own, that give none, with `why`: `not_ready` (`why` of `provider.list`
  says more), `signed_out`, or `not_said`, one that never said what it offers on that account.

#### `bot.starts`, `bot.set_starts`

The models a new bot starts with (`docs/bots.md`, "What a new bot starts with"). `bot.starts` takes no
params and answers `{"models": {…}}`, in the form of a bot's own `models`, or `{"models": null}` while the
user chose none. `bot.set_starts` takes that whole (`null`, or one that says nothing, chooses none again)
and answers the same; a model its program does not offer is refused, as for a bot. They are kept in
`new-bot.toml` of the configuration folder, and said changed by `bot.starts_changed`.

`bot.create` takes of them what its `models` leaves out, each part on its own: the bot's own model when none
of `bot`, `bot_provider` and `bot_effort` is there, its sessions' when neither `sessions_models` nor
`sessions` is, its helpers' when none of `helpers_models`, `helpers` and `helpers_as_sessions` is. A
key that is there, even `null` or empty, is a choice. A model that cannot run any more is left out.

#### `bot.remove`

`{"bot"}` → `{"bot": "<id>"}`: its process stops, and its settings, its conversation and its
agent record go.

#### `bot.hide`, `bot.unhide`, `bot.hidden`

`{"bot": "<id>"}` → `{"hidden": [<id>]}`: which bots this machine's window does not show (#2101),
kept as the hidden projects are (`project.hide`), under their own key of the window's state
(`hidden_bots`, in the order they were hidden). The bot is named by its id, the key of its row, and
not looked up: one of another machine not reached for now is hidden or shown all the same. Hiding
twice is hiding once; `bot.hidden` (`{}`) answers the same list. The three are of the machine alone
(`Local`): the bot is left as it is, nothing is sent to its machine, and a device that follows over
a link reads and changes none of it. A window reads it when it opens (`window.get`, `hidden_bots`)
and asks the daemon at each change it makes. A change of the list is said by `bot.hidden_changed`
(`docs/events.md`), and `bot.list` marks each bot (`hidden`), for a program that follows the bots.

### The routine methods

Routines (`docs/design.md`, "Routines"): work the daemon starts by itself, each run a new root
session of the routine's project, at its time or when its event comes. A routine in a result:

```json
{"id": "a1b2c3d4e5f6", "name": "Tickets to review", "project": "app",
 "prompt": "List the tickets waiting for my review",
 "agent": {"provider": null, "model": null, "effort": null},
 "schedule": "weekdays 08:30", "event": null, "zone": "Europe/Paris", "mode": "read_only",
 "rings": "something", "paused": false, "missed_hours": 12,
 "next_at": 1795000200000, "delayed": null, "created_at": 1794900000000,
 "updated_at": 1794900000000, "made_by": null, "edited_by": null, "bot": null}
```

- `schedule`: days and an hour, never a cron line: `every day 07:00` (`daily 07:00`),
  `weekdays 08:30`, `weekends 10:00`, a day of the week (`mondays 09:00`, `monday 09:00`).
  `zone`: the IANA zone it is read in, the machine's when null. Null for a routine that runs on an
  event.
- `event`: what it runs on instead of a schedule, null for a scheduled one; a routine has one or
  the other, never both:

  ```json
  {"kind": "workflow_run", "repository": null, "workflow": "nightly.yml", "branch": "dev",
   "started_by": "schedule", "outcome": "failed",
   "not_before": "08:00", "at_most_once": "day", "new_session": false}
  ```

  `kind` and its own fields: `workflow_run` (`repository`, `workflow`, `branch`, each null for any
  of the project's; `started_by` one of `schedule`, `push`, `manual`, `pull_request`, `any`: `any`
  is a schedule, a push or a run by hand, never a pull request's, and a fork's run never counts;
  `outcome` `failed` or `any`), `review_requested` (`repository`, null for any), `mentioned` (`tracker_project`, null for
  any), `assigned` (`tracker_project`, `type`, each null for any). A repository is named by its
  path in the project or `owner/name`; a tracker's project by its Jira key (`ABC`), or the
  `owner/name` of a tracker of GitHub issues. Every kind also has `not_before` (`HH:MM` in the
  routine's zone, or null: an event earlier in the day is held until then), `at_most_once` (`day`,
  `hour` or null: an event once a run started in that period is let go) and `new_session` (false:
  an event while the last run's session is open is delivered to it). A field left out is its
  default (null, `any`, false); a field that is not the kind's is `invalid-params`
  (`docs/design.md`, "Routines").
- `mode`: `read_only` (every call that writes is refused, in every mode of the session, whatever
  the prompt says; reads go through), `ask` or `auto` (the gate as for any session in that mode).
- `rings`: `something` (a notification when the run has something to say), `new` (only when its
  result lists an item the last result did not) or `never` (its history only).
- `agent`: the provider, model and effort each run starts on; null for those of a new session.
- `next_at`: when the next run is due, null while it is paused and for a routine of an event;
  `delayed`: why that is later than
  the schedule says (the quota of its provider is spent: the run waits for the reset), null
  otherwise.
- `missed_hours`: a run missed while the daemon was off runs once at its next start when it was
  due less than that many hours before (1 to 168, 12 by default); an older one is skipped.
- `made_by`: the session whose agent made it with the tool `routine` (`docs/tools.md`,
  "Routines"), `{"session", "title"}`, its title as it is now (null while it has none); null for
  one the user made. Set when it is made, never changed: an edit, the user's or an agent's, keeps
  it. The user edits and removes such a routine as any other. A run of such a routine starts no
  higher than that session's mode at the time of the run: `auto` runs in Ask while it is in Ask
  (an ended session's last mode; Ask when it is gone), and the run's `mode` says the one it got.
  Cleared when it names a bot and that bot is removed: the routine is the user's then, and runs
  in its own mode.
- `edited_by`: the session whose agent edited it last with the tool `routine`, as `made_by`
  is given; null while no agent has. The user's own edits leave it as it is; cleared, as
  `made_by`, when its bot is removed.
- `bot`: the bot that owns it (`docs/bots.md`, "Its routines"), `{"id", "name"}`, its name as
  it is now: the bot that made it with the tool `routine`, which each run's end wakes. Null for
  one the user or a session made, and once the bot is removed: the routine stays, the user's.
  Set when it is made, never changed by an edit.
- `name`: unique across projects; one shaped as a routine's id (twelve hexadecimal digits) is
  refused, since `routine` takes an id or a name.

A run in a result: `{"id", "routine", "due_at", "started_at", "ended_at", "session", "mode",
"outcome", "summary", "why", "trigger", "opened", "items", "left", "body"}`. `session` is its root session (null for a skipped run), kept once it
ended; `mode` the routine's when it started; `outcome` is `running`, `something`, `nothing`,
`goes_on` (it said something and its session goes on as any session), `skipped` or `failed`;
`summary` the one line its result said; `why` why it was skipped or failed (`delivered to its
session still open, <session>` for an event given to the last run's session instead); `trigger`
what started a run of an event, as the forge or the tracker said it (masked), null otherwise; `opened` whether the
user opened its result (`routine.open`). `items` is the list its result gave, in the agent's
order (`routine_result`, `docs/tools.md`): each `{"id", "title", "link", "text", "tags", "group",
"new"}`, `link`, `text` and `group` null when not given, `tags` an array, and `new` true when the
routine's last result (the last run that gave one) did not list its id, which every item of a first
result is; `left` is what that last result listed and this one does not, `[{"id", "title"}]`, said
with this run only; `body` the markdown given beside the items, null without. Both lists are empty
for a run with no list. The texts are masked and have no control character.

#### `routine.list`

`{"project"?}`: `{"routines": [...], "zone"}`, by name, each with `last`, its last run, null before
the first, `running` whether a run of it is under way (one running, or one whose work goes on in
a session still open), whatever came after it (a run due meanwhile is skipped and is then the
last), and `unread` its results with something to say not opened: what a project's Routines tab
counts (#1893). `routine.show` and the routine of `routine.changed`, `routine.ran` and
`routine.opened` say both too; `zone` is the IANA name of the time zone of the daemon's machine, which a routine
without its own runs in, null when the machine's has none.

#### `routine.show`

`{"routine"}`, its name or id: `{"routine", "runs"}`, its last 50 runs, the last first.
`not-found` for none.

#### `routine.add`

`{"name", "project", "prompt", "schedule" | "event", "zone"?, "mode"?, "rings"?, "provider"?,
"model"?, "effort"?, "missed_hours"?}`, a `schedule` or an `event`; `mode` is `read_only` and
`rings` `something` when left out.
Answers `{"routine"}`. `invalid-params` for both a schedule and an event, or neither, a schedule,
event, zone, mode or ring it cannot read, an empty name or prompt; `not-found` for a project Flottille does not know; `refused` for a name another
routine has, or an agent that cannot be chosen.

#### `routine.edit`

`{"routine", ...}` with any field of `routine.add`; `name` renames it. An empty `zone`,
`provider`, `model` or `effort` goes back to the default. A new schedule or zone sets the next run
again. A `schedule` replaces the routine's event, an `event` its schedule (the whole event: its
fields left out are their defaults), and what the old event saw or held is forgotten; both at once
are `invalid-params`. Answers `{"routine"}`.

#### `routine.run`

`{"routine"}`: starts a run now, whatever its schedule: `{"run"}`, its session given. `refused`
while its last run is under way: a routine never runs twice at once.

#### `routine.pause`, `routine.resume`

`{"routine"}`: no run starts while it is paused (`next_at` null); resumed, its next run is the
schedule's next. Answers `{"routine"}`.

#### `routine.remove`

`{"routine"}`: forgets it and its history; the sessions of its runs stay, as any session.
`{"removed": "<name>"}`.

#### `routine.open`

`{"run"}`: the user opened the run's result (a window's result page): it is no longer unread.
`{"run"}` with `opened` true, the first time's moment kept; opening it again changes nothing.
`not-found` for no such run. A result with something to say (`something`, `goes_on`) that was not
opened is **unread**: `routine.list` and `routine.show` give each routine's `unread`, how many
there are, which a window shows as a dot and a count. A run that ended before results could be
opened counts as opened. Emits `routine.opened`.

Every change emits `routine.changed`, each run's outcome `routine.ran`, each result opened
`routine.opened` (`docs/events.md`).

### `usage.stats`

`{"project"?, "since"?, "until"?, "by"?, "also"?}`. What the agents of this machine used over a period, in
weighted tokens, and the tasks they went to (`docs/usage.md`). `since` and `until` are in
milliseconds: the turns that started in `[since, until)` count; `until` is now and `since` 30 days
before it when left out (`invalid-params` when `since` is after `until`). `project` keeps one
project's turns, every project's without. `by` splits them: `day` (the default, a day of the
machine's time zone, `2026-11-30`), `hour` (an hour there with its offset from UTC,
`2026-11-30T14:00+01:00`), `model`, `provider`, `role`, `tuning`, `effort`, `purpose`,
`account`, `bot`, `project` or `session`, or by two joined by a comma (`purpose,effort`), each part of the first split by the
second (`invalid-params` for another word, or the same twice); `also` lists other splits of the same turns, answered in one call. It answers:

```json
{
  "project": null, "since": 1793000000000, "until": 1795592000000, "by": "tuning",
  "zone": "Europe/Paris", "first": 1788000000000,
  "weights": {"input": 1.0, "cache_write": 1.25, "cache_read": 0.1, "output": 5.0},
  "total": {"weighted": 1350.0, "input": 300, "output": 20, "cache_read": 1000,
            "cache_write": 40, "missing": 0, "cache_read_share": 0.074,
            "cache_hit": 0.746, "too_short_to_cache": false},
  "before": {"since": 1790408000000, "until": 1793000000000,
             "total": {"weighted": 1200.0, "...": "..."}},
  "tasks": {"merged": 1, "failed": 1, "in_progress": 0, "unknown": 0, "finished_cost": 1250.0,
            "cost_per_merged_task": 1250.0},
  "filled": {"instructions": 300.0, "files": 450.0, "tools": 350.0, "replies": 100.0,
             "compaction": 100.0, "memory": 0.0, "unknown": 50.0},
  "weeks": [{"week": "2026-11-23", "weighted": 900.0, "merged": 1, "failed": 1,
             "cost_per_merged_task": 900.0, "failed_share": 0.5, "cache_read_share": 0.05,
             "refused": 4, "tunings": ["filters,outline"], "tuning_changed": false,
             "change": null},
            {"week": "2026-11-30", "weighted": 450.0, "...": "...", "tuning_changed": true,
             "change": {"cost_per_merged_task": -0.5, "failed_share": -0.5,
                        "cache_read_share": 0.1, "refused": -2}}],
  "costliest": [{"project": "app", "workspace": "login", "weighted": 900.0, "outcome": "merged",
                 "turns": 12, "refused": 3, "compactions": 1, "tool_output_share": 0.61,
                 "filled": {"instructions": 120.0, "...": "..."}, "session": "4f2a9c01d3e8",
                 "title": "Add the login", "bot": "b71c", "last": 1795500000000}],
  "reviews": {"count": 2, "weighted": 600.0, "per_review": 300.0, "agents": 4,
              "agents_per_review": 2.0, "efforts": ["xhigh"], "share_of_task": 0.24},
  "groups": [{"key": "outline", "weighted": 1350.0, "input": 300, "...": "...",
              "tasks": {"merged": 1, "...": "..."}}],
  "calls": [{"week": "2026-11-23", "refused": 4, "failed": 1, "reasons": [
               {"tool": "run", "reason": "refused: shell syntax is not allowed: `|`.",
                "count": 3, "session": "4f2a9c01d3e8", "agent": "9b7e1a20c4f5"}, "..."]},
            {"week": "2026-11-30", "refused": 2, "failed": 0, "reasons": ["..."]}]
}
```

`zone` is the machine's time zone by its IANA name, which its days and hours are of (`null` when it
has none), and `first` when the first turn ever recorded started, whatever the period (`null` before
any). `total` sums every turn, those in `main` included: `weighted`, the counts it is made of, `missing`
(the rows that lacked one of them, counted 0), `cache_read_share`, the part of `weighted` that
was cache reads (`null` with nothing used), `cache_hit`, the part of the context (`input`,
`cache_read` and `cache_write`) read from the cache (`null` with no context; `docs/usage.md`, "The
cache"), and `too_short_to_cache`, true when tokens were used and every turn was Claude's and said
its cache writes and reads, all 0: its prompts were under what the model caches (`docs/usage.md`,
"The small model and the cache"). `before` is the period before, as long, which ends at `since`: its
`total` alone, the same parts. `tasks` counts the workspaces the turns were in by
outcome (`merged`, `failed`, `in_progress`, and `unknown` for a project with no forge), with the
cost of the finished ones and the cost per merged task (`null` when none was merged). `reviews`
is the cost of a review (`docs/usage.md`, "The cost of a review"): the turns of `review`, their
`weighted` tokens, the reviews they were (`count`), their distinct `agents`, and, `null` with no
review, the cost of one (`per_review`), the agents of one (`agents_per_review`) and its share of
the cost per merged task (`share_of_task`, `null` with none merged too); `efforts`, the efforts
its agents ran at, sorted. Each of `groups`, in the order of its `key` (an empty key is a model
not said, no tuning on, or no effort; `unknown` an effort or a purpose a turn recorded before them
does not say), has the same parts as `total` and its own `tasks`. Split by `account`, a key is the
name of the account the turn ran on (`Codex · Work` when another provider's turns have that name
too), `unknown` for a turn
recorded before the account was. Split by `hour`, the groups come in the order the hours passed; an
hour, as a day, with no turn is left out. Split by `bot`, a key is the bot's id, empty for the turns
of none and `unknown` for those whose bot is not known (`docs/usage.md`, "The bot"), with its name as
`title` (`null` for these two); the groups come the costliest first. Split by `purpose`, a key is one
of `session`, `review`, `judge`, `compaction`, `routine`, `memory` and `bot`. Split by `model`, a row of
Claude recorded with an alias is counted under the model it stood for when its agent's rows say it, and
a group of an alias whose model is not known has `"alias": true` (`docs/usage.md`, "The
model"). Split by `session`, the key is
the session's id, with its `title` (`null` when it has none); the groups come the costliest first,
the first 20, and one last group with an empty key and `others`, how many sessions it sums, when
there are more. Split by two, each group has `split`, its own groups by the second. `also`, `{}`
when none was asked, holds the `groups` of each split asked, by its name (`{"model": [...]}`,
`{"purpose,effort": [...]}`). `calls` counts the tool calls of the agents that ended `refused` or
`failed` (`docs/events.md`, `agent.tool_served`) in the period, of the project's agents when one is
asked, by week, the oldest first: `week` is the Monday it starts on, in the machine's time zone; a
week with neither is left out. Its `reasons` are its ten most frequent, the most frequent first
(then by tool and reason): the calls of one `tool` whose answer, as the agent's report of the call
holds it (`agent.tool_call`), starts with the same sentence, `reason`, masked and cut at 200
characters (`null` when the call had no key, which only Claude's agents give, or the agent
reported no answer among its next 50 reports), with their `count`, and the `agent` of the
last of them and its `session`, the root of its tree, which a client opens. Nothing is recorded for
them: they are read from the period's events. `filled` is `weighted` by what filled the agents'
context (`docs/usage.md`, "Where the tokens go"): `instructions`, `files`, `tools`, `replies`,
`compaction`, and `unknown` for the turns recorded before it was; their sum is `weighted`. `weeks`
is the weekly trend (`docs/usage.md`, "The weekly trend"): every week of the period from the
first that had a turn or a refused call, the oldest first, `week` its Monday in the machine's
time zone, a week with no turn between them included (its `weighted` 0). Each has its `weighted` tokens, its `merged` and `failed` tasks and
`cost_per_merged_task` as `tasks` counts them, `failed_share`, the part of its finished tasks
that failed (`null` with none finished), `cache_read_share`, `refused`, its calls refused,
`tunings`, the sets of optimisations its turns ran with (sorted, `""` for none on), and
`tuning_changed`, true when they are not those of the last week before it that had turns.
`change` is its change from the week before, `null` when that week had no turn: the cost per
merged task as a ratio (`-0.5`: half), the two shares as differences, the refused calls as a
count; each `null` when one of the two weeks has none. `costliest` lists the ten tasks that cost
the most in the period, the costliest first (then by project and workspace): its `project`,
`workspace`, `weighted` tokens, `outcome` (`merged`, `failed`, `in_progress` or `unknown`),
`turns`, `refused` (the calls refused of the agents whose turns it holds), `compactions` (the
compactor's turns in it), `tool_output_share` (the part of `weighted` that files read and tool
outputs filled, `null` when none of its turns recorded what filled its context), `filled` (as
above), `session`, the session that cost it the most, which a client opens, with its `title` (`null`
when it has none) and the `bot` it was for (its id, empty for none, `null` when not known), and
`last`, when the last turn of the task in the period started. The cost in US
dollars is never in it.

### `done.show`

`{"project"?, "bot"?, "from"?, "to"?, "by"?, "by_ticket"?, "zone"?, "fresh"?, "view"?}`: what was done between two days
([`done.md`](done.md)). `from` and `to` are days (`2026-12-14`), both included, in `zone` (the
machine's without); the last seven days when left out; 366 at most. `project` keeps one project,
`bot` (its id or its name) reads those of its scope with its own tasks and decisions, every project
without either. `by` keeps one person: `me`, a login, an e-mail or a name, or a
person as `people` says them (`{"name", "emails", "logins", "ids"}`, and `source`, one of its
`sources`, for someone known by a name alone). `by_ticket` groups by
ticket rather than by day. `fresh` goes past what is kept of the period, read at `read_at`. `view` names the view that
asks: its next read ends this one, answered `replaced`. It reads the forge, the tracker and the other machines: it answers in
seconds, not at once. `refused` for a period, a zone or a person that is none or several,
`not-found` for no such project or bot. It answers:

```json
{
  "from": "2026-12-14", "to": "2026-12-20", "zone": "Europe/Paris",
  "project": "app", "bot": null, "projects": ["app"], "by": null, "by_ticket": false,
  "read_at": 1797800000000, "nothing": null,
  "totals": {"pulls": 1, "tickets_closed": 1, "tickets_moved": 0, "seconds": 5400,
    "commits": 0, "sessions": 0, "tasks": 0, "decisions": 0},
  "said": "1 pull request merged, 1 ticket closed, 1h30 logged",
  "groups": [{"key": "2026-12-15", "name": "2026-12-15", "url": null, "lines": [
    {"id": "pull:https://github.com/acme/app/pull/12", "kind": "pull", "at": 1797328800000,
      "day": "2026-12-15", "who": {"id": "maya", "name": "Maya Lind"},
      "by": {"id": "kim", "name": "Kim Doe (you)"}, "what": "#12 Add the export", "detail": null,
      "ticket": "ABC-1", "url": "https://github.com/acme/app/pull/12", "project": "app",
      "repository": ".", "seconds": null, "agent": null, "machine": null}]}],
  "people": [{"id": "maya", "name": "Maya Lind", "you": false, "emails": ["maya@example.com"],
    "logins": ["maya"], "ids": ["5b10a2844c20165700ede21a"], "sources": ["GitHub", "Jira", "git"]}],
  "apart": [], "not_read": [{"project": "app", "source": "Time logged", "machine": null,
    "why": "…", "key": "time"}],
  "markdown": "# What was done, …"
}
```

A line's `kind` is `pull`, `ticket_closed`, `ticket_moved`, `time`, `commit`, `session`, `task` or
`decision`; `who` is `null` when no source names anyone, `by` is who merged a pull request, `agent`
the session that reported or the bot, `machine` the other machine a session, a task or a decision is
on. A group's `key` is a day, or `<project>/<ticket>` with `by_ticket` (empty for the lines of no
ticket, the last group). `people` are those seen in the period, whoever `by` keeps; the answer's `by` is the person kept, as
one of them. `nothing` is the sentence for no line, `said` then `null`. `read_at` is when the forges
and the trackers were read. `not_read` says
what could not be read, and `apart` who could not be matched. `markdown` is the whole, in words.

### The memory methods

The memory of the work (`docs/memory.md`): dated entries Flottille records itself, from the
events of the core, with no agent and no token, each of one project (`scope` `project`) or of the
user (`global`). Recorded, always of the project the event happened in:

| Type | From | Its title |
|---|---|---|
| `session` | `agent.created` of a root, `agent.titled`, `agent.reported`, `agent.ended`, `agent.failed` | `"<its title>" started`, `reported`, `ended` or `failed`; its body a line each: `Started:` (when, and its workspace and branch), `Reported:` (the report's first 600 characters), `Ended:` or `Failed:` (the reason). A child is not recorded: its parent read its report. |
| `pull` | `item.opened`, `item.merged`, `item.closed` of a pull request | `Opened #212 "<title>"`, `Merged #212 "<title>" into <base>`, `Closed #212 "<title>" unmerged` (`api#212` in a project of several repositories); its body the base, the branch, the head commit, the merge commit and the link. A merge the forge names the commit of gives the entry that commit and the files it changed against its first parent, read from the repository: at the record when the repository has the commit, else at the first `memory.list` or `memory.show` after it was fetched, then kept (no event: what the commit changed is no change of what the entry says). 20 files at most; when the merge changed more, a line of its body says how many (`Files changed: 34, the first 20 kept`). A rebase merge's commit is the last one it replayed: its files are that commit's alone. One first seen merged or closed is recorded so. The sessions that worked in a workspace of that branch are among its sources. |
| `ticket` | `item.closed` of a ticket, and its reopening (`item.changed`, `state` from `closed` to `open`) | `Closed #208 "<title>"`, `Reopened …` (a Jira key for a Jira work item) |
| `request` | `approval.decided` by the user: a denial, or an allowed request of the class `base` | `Denied: <what it asked>`, `Allowed against the strong warning: <what it asked>`; its body why it was held |
| `answer` | `agent.answered`: the answers given from the ask's card, or a message of the user written with its card in front of them | The first line of its first question; its body each question with its answer |

One entry per session, pull request, ticket, request and ask, updated as it goes. A pull request's
or a ticket's title is text from outside Flottille: the entry's `outside` names `title`. Every text
is masked before it is stored. The first start of the version with the memory fills the last 30
days in once, from the events the store holds, each such entry `filled`; what happens while the
memory is off, on the machine or in a project, is never recorded later. The entries stay while it
is off.

An entry:

```json
{"id": "M-212", "scope": "project", "project": "web", "type": "pull", "at": 1794931391000,
 "written_at": 1794931392000, "updated_at": 1794931392000, "by": "flottille",
 "title": "Merged #212 \"Retry failed uploads\" into main",
 "body": "Base: main\nBranch: fix/208-retry\nHead commit: 4e1c9a0…", "fields": {}, "files": {},
 "commits": {}, "state": "current", "corrected": false, "outside": ["title"], "filled": false,
 "pinned": false, "sources": [{"kind": "pull", "value": "#212"}, {"kind": "session", "value": "3f2a9c1b7d4e"}],
 "links": []}
```

`id` is `M-<n>`, `G-` and 8 characters for one the global memory left (`docs/memory.md`, "What was
global"), of the scope `global`. An entry of a bot's
own memory (`docs/memory.md`, "A bot's memory") is of the scope `bot`, with its `bot` (the bot's
id) and no `project`, `M-<n>` as a project entry; every other entry's `bot` is `null`. An entry
filed from a bot's note says the bot's name in its `noted_by` (`"bot": "Dev"`). `at` is when what it
says happened (a merge's time as the forge says it), in milliseconds; `by` is `"flottille"` for a
recorded entry. `sources` are `{kind, value}`: `session` (an agent's id), `pull` and `ticket`
(`#212`, `api#212`, `ABC-41`), `request` (its number). `links` are `{kind, entry, way}`.
`files` are the paths it is about per repository (`{".": ["src/upload/retry.ts"]}`), `commits` the
commit it was true at per repository (`{".": "4e1c9a0…"}`).

`memory.list` and `memory.show` give each entry its `stale` mark, read from git at each read and
never stored (`docs/memory.md`, "Stale and wrong entries"): `null` for an entry with no files and
commits, or one whose repositories git cannot read; else

```json
{"stale": true, "gone": false,
 "repositories": [{"path": ".", "base": "origin/main", "commits": 2}]}
```

For each repository of its commits: its base (for a recorded pull request, the branch it was
merged into first, then the repository's base rule: the first of those with a tracking ref, as
last fetched, else the first the repository has itself; nothing is fetched, and each base is read
once per call) and how many
commits of the base after the entry's touched one of its files (`git rev-list --count
<commit>..<base> -- <files>`), or `"gone": true` when the repository does not have the entry's
commit (removed, or not fetched yet). `stale` is whether one of them counts any. What git said is
kept per entry and tip of the base, in the daemon's memory alone. A stale entry stays as it is.

- `memory.list {project?, bot?, scope?, words?, since?, until?, type?, ticket?, pull?, file?,
  session?, by?, state?, limit?, cursor?}` answers `{"entries": [...], "cursor", "total"}`: newest first, or best matched
  first with `words` (searched in titles, bodies and fields, each word a prefix). With `project`,
  the project's entries;
  with `bot`, that bot's own memory alone (`scope` `bot`), on the bot's machine; without either, or
  with `scope` `global`, those the global memory left. `since` and `until` are a day (`2026-11-01`, in UTC; `until`
  takes the whole day) or an instant (`2026-11-12T13:00Z`); `ticket` and `pull` a number
  (`212`, `#212`, `api#212`) or a key; `file` a path or a folder; `session` an agent's id;
  `by` who wrote it (`flottille`, `writer` or `user`); `state` `current` (the default) or `all`. A
  page holds `limit` entries (50 by default, 200 at most), and `cursor` is the next page's, `null`
  after the last; the first page says `total`, how many entries every page holds together. `not-found` for a project there
  is none of, `invalid-params` for a scope, a state, a date or a cursor that is not one.
- `memory.show {id}` of a note (`N-12`) answers `{"note": {"id", "project", "agent", "session",
  "at", "state", "entry", "why", "said"}}`: `state` is `waiting` (`why` says why, `at` when it was
  taken), `filed` in `entry`, `updated` (merged into `entry`) or `dropped` (`why`), `at` then when
  it ended, `said` the same in a sentence. `not-found` for a note there is none of, or whose end is
  no longer kept (90 days, the last 2,000).
- `memory.show {id}` answers `{"entry", "revisions"}`, whole, `revisions` the texts updates
  replaced, oldest first (`{at, by, title, body, fields}`; `by` says who wrote that text,
  `{"by", "noted_by"}`, and `"edited": true` when the user's edit replaced it); `not-found` when
  there is no such entry.
- `memory.settings {project?}` answers `{"on"}`, whether the memory is on on this machine
  (`memory.toml` of the configuration folder, `on = false` when it is off), and with `project`
  `{"project": {"name", "on"}}`, the project's own switch (`[memory] on = false` in
  its file). It says `"global_left"` too, how many entries the global memory left on this machine.
- `memory.set {on?, project?, writer?, digest?}` turns it on or off on this machine, or
  in the project, and answers as `memory.settings`. A change emits
  `memory.settings_changed`. `writer`
  (`{"provider", "model"?, "effort"?}`, this machine's, never a project's) chooses the memory
  writer's model, `[writer]` of `memory.toml`; `invalid-params` for a provider there is none of or
  a model it does not offer. `digest` (this machine's, never a project's) is the size of the
  digest a root session starts with, in tokens, 0 to 1500, 0 for none (`digest` of `memory.toml`,
  600 when it says none; `docs/memory.md`, "The digest").
- `memory.settings` also answers `"writer"`, the memory writer's `{"provider", "model", "effort",
  "picked"}` (`picked`: Flottille chose it, the smallest model of the first provider ready, written
  once while the user chose none; `null` while no provider is ready), `"notes_waiting"`, and
  `"digest"`, the digest's size in tokens.
- `memory.notes {project?}` answers `{"notes": [...], "projects": {<name>: {"failures", "why",
  "waits_for_settings"}}, "writer"}`: the notes not filed yet, oldest first, each `{"id": "N-3",
  "project", "agent", "noted_by": {agent, session, title, role, place, branch}, "at", "text",
  "why", "sources", "outside", "batch", "waits"}` (`batch` `null` while the turn it was taken in
  runs; `waits` why it waits: its turn is not over, the memory is off, its last try failed and how),
  and why each project's wait (its last error, `the memory is off`). It also answers `"ended"`, what
  became of the last 200 notes that ended, the newest first, each `{"id", "project", "agent",
  "session", "at", "state", "entry", "why", "said"}` as `memory.show` answers it. A bot's notes are of no project:
  their `project` is `""`, and so is the key of their wait, which follows the memory of the
  machine and its writer settings, never a project's switch.
- `memory.file_now` files every project's notes waiting now, their failures forgotten, and answers
  `{"projects"}`, those it files.

**The user's corrections** (`docs/memory.md`, "Who writes", "Stale and wrong entries"). Each
answers `not-found` for an entry there is none of, and emits the event it says.

- `memory.write {scope, project?, bot?, type, title, body?, fields?, at?, sources?, replaces?}`
  writes an entry of the user's, `by` `"user"`, and answers `{"entry"}` (`memory.written`). `scope`
  is `project` (with `project`) or `bot` (with `bot`, its own memory, on the bot's machine);
  `global` is `refused`, there being no global memory any more, as it is by `memory.move`. The type is one the user writes (`writers` `agents` or `user`), not retired; `fields` are its own, each a text of 1,000 characters at most, its required ones there.
  `at` is a day or an instant, now when left out; `sources` are `{kind, value}` (`session`,
  `ticket`, `pull`, `file`, `commit`). `replaces` names an entry of the
  same type and scope, then `replaced` (`memory.changed` `replaced`). `refused` for a recorded
  type or a retired one; `invalid-params` otherwise.
- `memory.edit {id, title?, body?, fields?, at?}` changes what it says: the text it had is kept as
  a revision (`memory.show`), and it is `corrected`, which the memory writer never updates
  (`memory.changed` `edited`). `fields` named replace those of the same name. `refused` for a
  recorded entry: what Flottille saw is removed, never edited.
- `memory.move {id, scope, project?, bot?}` moves a written entry to another project,
  or into a bot's own memory (`scope` `bot`, with `bot`, its id, and no `project`; on the
  bot's machine), and answers `{"entry", "from"}`. It leaves its sources, files, commits and links, which
  were its old place's. One the global memory left takes a new id (`M-<n>`), and `memory.show` of the old one answers the entry with `"moved_from"`
  (`memory.changed` `moved`, `id` the old, `to` the new). Wherever it goes, it keeps of each note
  only its agent's role and time, and drops its revisions, which were its old place's text.
  `refused` for a recorded entry; `not-found` for a bot there is none of.
- `memory.remove {id}` deletes the entry, its revisions, links, sources and words, and answers
  `{"removed"}` (`memory.changed` `removed`).
- An entry a removed or moved one replaced, which nothing else replaces now, is `current` again
  (`memory.changed` `current`). A `replaces` link goes one way, from the new entry to the one it
  replaces; `links` shows it on both, `way` `to` on the new one and `from` on the old.
- `memory.pin {id, pinned}` pins or unpins it, and answers `{"entry"}` (`memory.changed`
  `pinned`, `unpinned`).
- `memory.types` answers `{"types": [{name, when, writers, fields, by, retired}]}`, the
  built-in ones first; `by` is `built-in`, `user` or `writer`.
- `memory.type_set {name, when, writers?, fields?}` adds a type (`by` `user`; `writers`
  `agents` by default, or `user`; `fields` `[{name, required}]`), or
  edits one: a built-in one's sentence only (`refused` for anything else), any part of one the user
  or the writer defined. A name is lower-case words joined by `_`.
  Answers `{"type"}` (`memory.type_changed` `added`, `edited`).
- `memory.type_retire {name}`: the type takes no new entry, its entries stay (`refused` for a
  built-in type). Answers `{"type"}` (`memory.type_changed` `retired`).

**Retention and the cut** (`docs/memory.md`, "On disk"). `memory.settings` also answers
`"keep"`: `{"recorded_days": 365, "written_days": null, "entries": 20000, "notes": 20}`, this
machine's, `[keep]` of `memory.toml`. `memory.set {keep: {recorded_days?, written_days?, entries?,
notes?}}` sets them (1 to 3,650 days, `written_days` 0 for until removed; 100 to 1,000,000
entries; 1 to 200 notes per agent and per session), with `memory.settings_changed` `{keep}`. When
the daemon starts and then once an hour, from the sweep, in each project where the memory is on,
its written entries older than their days go when their days are set, then its recorded ones
older than theirs, unless pinned, linked to another entry, or, for a recorded one, named as a
source by a written entry of the project (the same session, pull request, ticket or request);
then, above `entries` in a project, its oldest recorded entries go first, then its oldest written
ones, never a pinned one, one another entry links to, nor one that replaces another. Each bot's own
memory is cut so too, by the same days, above 1,000 entries of the bot. A project or a bot that
lost any emits `memory.cut`. Nothing is cut while the memory is off, on this machine or in the
project, nor while `memory.toml` cannot be read.

**Notes and the memory writer** (`docs/memory.md`, "Who writes", "The memory writer"). A session's
agent calls `memory {action: "note"}`: the note is kept before the call is answered
(`memory.noted`), 20 per agent and 20 per session at most
(`keep.notes`). When its turn ends, its notes are one
batch, which one run of the memory writer files: an ACP session of the writer's model, bare, in an
empty folder of the state folder (`memory writer`), served Flottille's MCP server with its own
`memory` tool alone (`types`, `recall`, `show`, `write`, `define_type`, `drop`), 5 minutes at most
(a run past it is counted, with no counts, and fails). It writes an entry of
the batch's project, or of the bot's own memory. `update`,
`replaces`, `related` and `distinct_from` name entries of the same place. `update` and `replaces` change only an entry it
filed, never one the user wrote or corrected. A `user_said` is three words at least (four characters
in a script written without spaces), part of a message the user wrote in the noting agent's session
(or its root's), whenever it was sent. Each note is filed in an entry or dropped (`memory.filed`);
an entry it writes is `by` `"writer"`, its `noted_by` the notes it was filed and updated from. A run
that fails leaves its notes, and the batches after it are filed all the same: it is tried again at
the project's next batch, or ten minutes after its first failure and an hour after its second, and
after three failures once the writer's settings change or its provider is ready, or at
`memory.file_now`
(`memory.writer_waiting`). Its turns are counted under the purpose `memory` (`docs/usage.md`).

### `test.advance`

`{"ms"}`. Only when the daemon runs with `FLOTTILLE_TEST_CLOCK` set (`docs/agents.md`, "For tests
and development"); otherwise `unknown-method`. Moves the daemon's clock `ms` milliseconds ahead and
runs the sweep at once: `{"now"}`, the clock's time.

### `test.restart`

No parameters. Only in a test build run with `FLOTTILLE_TEST_CLOCK` set; otherwise
`unknown-method`. A restart to update as Restart now asks it, nothing staged: the daemon stops (its
bots compacting first, `daemon.stop`) and starts again from its own binary. `{}`.

### `test.travel`, `test.travel_back`

Only in a test build run with `FLOTTILLE_TEST_TRAVEL` set; otherwise `unknown-method`. What
`agent_launch` will start on another machine (`docs/remote.md`, "What travels"), until it does.
`test.travel {"machine", "project", "launch", "workspace"?, "corrupt"?, "hold_ms"?}` sends the
code of a workspace of the project, or of the project's own folder, to the machine for that launch
(`hold_ms`: how long each bundle stays offered before that machine is told of it):
`{"workspace", "branch", "folder", "repositories"}`, the workspace made there, and for each
repository its path, the commits sent and the bundle's prerequisites. `test.travel_back
{"launch"}` sends back the new commits of the workspace made here for that launch: `{"machine",
"repositories"}`, each with its path, the commits sent and the ref they landed in. The other
machine answers either only in such a build too.

### The approval methods

The requests of the gate (`docs/tools.md`, "The gate"). A request in a result:

```json
{
  "number": 3,
  "agent": "3f9a1c0b7d2e",
  "call_key": "toolu_01",
  "tool": "fs_read",
  "call": {"path": ".env"},
  "reasons": [".env is a sensitive place (.env)"],
  "class": "base",
  "kind": "call",
  "says": [],
  "judgement": null,
  "held_by": "user",
  "forwards": [],
  "state": "pending",
  "decision": null,
  "created_at": 1792843730808,
  "decided_at": null
}
```

`call` is the call's arguments, every text cut at 500 characters and masked; the call itself is
kept whole, to be performed, and never sent. `held_by` is `user` or the id of the agent that holds
the request; `forwards` are the `{"by", "why"}` of each agent that passed it up. `state` is
`pending`, `denied`, `allowed`, or `cancelled` when the agent that asked or the one that held it
ended first; `decision` is `deny` or `once` once it is decided (a request decided `tree` or
`always` before the classes reads as `once`). `class` is `judge` or `base` (`docs/tools.md`, "The
gate"). `kind` is `call`, or `action` (a change of the project an agent asked for, `docs/tools.md`,
"The project"). `says` is what it does, in words, one sentence each: what the user allows (empty
for a `call`). `judgement` is the judge's verdict when one was asked in Auto, else `null`:
`{"by", "verdict", "reason"}`, `by` the provider and model that judged (`claude haiku`),
`verdict` `ask` or `failed` (it could not decide: `reason` says why), `reason` its sentence.

**A request's deed** (#2684). `deed` is what the call does, as Flottille reads it (`docs/tools.md`,
"What a request says"); `null` for a request asked before it was kept:

```json
{"code": "delete", "files": 214, "git": false, "undone": false,
 "says": {"title": "Delete 214 files?", "does": "Everything in the folder “out” is deleted. Git does not keep what is there now.", "button": "Delete them"}}
```

`code` is of a closed list, with the values of its kind beside it: `put_online` (`push`: `add`,
`overwrite` or `remove`),
`publish`, `commit`, `install` (`into` `project` or `computer`, `packages`, `package`), `delete`
(`files`, `more` when there are more than that, `git`, `history` when a `.git` folder goes with them), `change_file` (`name`, `new`, `git`), `read`
(`name`, `secrets` for a place where some are kept), `write_server` (`host`, `file`, `delete`, `entry`,
`headers`), `read_page` (`host`, `entry`,
`headers`), `connection` (`name`, `action`), `send`, `read_session`, `project`, `about`,
`workspace`, `service`, `routine`, `session`, `bot`, `connections`, `pull_request`, `checks`,
`ticket` (each with its `action` when it is known; `pull_request` with its `verdict` or `waived`, `bot`
with its `mode` in Full), and `unknown`. `runs_on`, `{"provider", "model"}`, is there for what a bot
starts on a model its user did not give it (`model` `null` for the provider's usual one). `outside` is there for what is outside of the project. A value that is not known is left
out. `git` says that git keeps all (`true`) or none (`false`) of the files as they are. `lasts` is
`exception` or `leave` when allowing it lifts a rule for longer than the call. `starts` names the
services a run, or a service's start, starts first, left out when there is none. `says` is the English: a client shows
it for a `code` it does not know. `undone` is `true` only when it is certain. No word of the agent's
is in it: its reason is `call.why`, shown under its name.

#### `approval.list`

`{"tree"?, "cursor"?}`. `{"requests": [...], "waiting", "more", "cursor"?}`, `waiting` how many wait in all, those left out
included: the pending requests the user holds, oldest first, the
first that fit in one answer ("What one answer holds"). A request
held by an agent is not there. Each is bounded, whatever it holds and whoever wrote it: a text of its
`says`, `reasons`, `judgement` or `forwards` is given up to 8,000 characters, one of its `call` up to
500 (8,000 for a `set_about`, which the window signs) (`‹+N chars›` says how many more), a list up to
100 items (`‹+N more›`, its last line when it is one of sentences), and each field within 64 KiB, its
keys counted. `cut` is `null`, or `{"chars", "items"}`: how
much of it is left out (#2217). `routine`, `{"id", "name"}`, is there on a request a run of a bot's
routine asks: the routine it is for (`docs/bots.md`, "Its routines"). `words` names all it says, whole, by a hash: an answer gives it back
(`approval.approve`). With `tree`, an agent's id: every request an agent of its root's
tree asked that reached the user: those that wait first, oldest first, then the decided and the
cancelled ones, the latest that fit after them, oldest first (`not-found` when there is no such
agent). The tree is the one `agent.tree` shows: the sessions an agent of it
launched to last (a led session), at any depth, are of it (#1696).

#### `approval.show`

`{"number", "from"?}`. `{"number", "text", "next", "bytes", "words"}`: the request whole, as text, by parts
that each fit a frame of the link: what it does, its call one argument after the other, why it was
held, what the judge and the agents that forwarded it said. Secrets are masked as in `approval.list`.
`from` is where the part starts, the `next` of the one before (its start when left out); `next` is
`null` on the last, `bytes` the whole text's. `not-found` for a request that never reached the user.
A request made before #2217 keeps its call cut as it was. Every client says on a card what is
missing from it, with Show all, which reads this.

#### `approval.approve`

`{"number", "discard"?, "steps"?, "words"?, "keys"?, "allow"?, "unlock"?}`. Allows the request, once: nothing it answers allows a later call.
`discard`, `true` for a workspace's removal only (`refused` for any other request), removes it
even with what would be lost (`docs/workspaces.md`, "Removal"). Without it, the removal of a
workspace whose card says something would be lost is `refused`, saying so, and the request still
waits: allowed so, it would remove nothing and be asked again (#2217). `words` are those of the request
as the user read it: once it says something else, the answer is `refused` with what it says now, and it
still waits. A client that gives none (one of before) may allow, never discard, nor allow a request
asked again: its answer may be to what it said before. `steps`, for a workspace's removal,
the labels of the teardown steps to run in place of those its card checked, and for a workspace's
creation (`workspace` `create`, `agent_launch` with `new_workspace`), of its setup steps; a label
with no step is `refused` and the request still waits; `refused` for any other request. `keys`, for a
connection's `add` or `edit`, are the keys it names that the vault lacks (`connection.proposed`, `keys`):
`{"<entry>": {"secret", "username"?}}`, all of them, kept and the connection written, or neither
(`docs/vault.md`, "A key given with its connection"). `allow` is what the user read that it needs of the
entries that exist (`connection.proposed`, `allows`), each fact as it was given: done with the write or
not at all, `refused` when the request needs something else since. Left out, the request waits for
`connection.share_entry` and `.bind_entry`, as for a client of before. A refusal repeats no secret, names in its `data`
the entry it is about (`{"key": "<entry>"}`) when it is about one, and leaves the request waiting.
A keyring that refuses a key is `unavailable`, saying why: nothing is written. `unlock`, `true` when the user is in front of it, lets a locked keyring ask them to open it. Answered `{"request"}` once it
is decided; the call is then checked again, performed in the background, and its answer stored for
the agent (`approval.settled`), except a `connections` write, which the call waits for (the user's
own Save does the same, up to 30 seconds for a server's tools) and whose answer then also says what
became of the connection: `{"request", "outcome", "failure"?, "connection": {"name", "state", "review", "trial"}}`,
`outcome` being how the write ended (`done`, or what it was not: `failed`, `refused`, `not_executed`,
or `asked_again` when the request waits for the user again,
with `failure`, the sentence that says why), `review` being `true` when the connection now waits for a
review the user can make, which the window opens at once, once the write is `done`, and `trial` how the
connection answered as the daemon tried it: `answers`, `key_refused` (its server refuses the key),
`no_answer`, or `null` when it was not tried (off, or awaiting review); `connection.add` and `.edit`
answer it too. A call is done only while what it does is still what was allowed (a command edited meanwhile is not
written; a session renamed changes nothing): otherwise the request is `pending` again under the
same number, with its new words and a second `approval.requested` (`docs/tools.md`, "The gate"). `not-found` when there is no such request; `refused` when it is held by an agent, or already
decided.

#### `approval.deny`

`{"number"}`. Denies the request: `{"request"}`, and the agent's answer is stored at once. The same
errors as `approval.approve`.

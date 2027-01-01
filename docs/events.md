# Events

Every change the daemon makes emits an event. Events are stored, numbered, and streamed to the
subscribers of `events.watch` (`docs/protocol.md`); `flottille watch [--after <n>]` prints them,
one JSON object per line. This file is the contract: an event is added here with the code that
emits it, and in the table of `crates/flottille-window/src/refresh.rs`, which says the lists it has
an open window read again.

## Shape

```json
{"seq": 12, "at": 1792843730808, "name": "daemon.started", "data": {"pid": 4242, "version": "0.1.0"}}
```

| Field | |
|---|---|
| `seq` | The event's number. Grows with every event, across daemon restarts; a number is never given twice. |
| `at` | When it happened, in milliseconds since the Unix epoch. |
| `name` | `<subject>.<what happened>`. |
| `data` | An object, its fields given per event below. A client ignores fields it does not know. |

An event emitted while the daemon serves a request of another machine's client has one more
field in `data`, `device`: the name of the member whose device signed the request
(`docs/remote.md`, "Requests from another machine's clients").

An event of a bot's compaction has one more field in `data`, `quiet: true`: its memory-first turn,
its new session's first turn when it takes nothing but what the compaction gives it again, and
the compaction's own events (`docs/bots.md`, "Its compaction"). It is stored, read by Flottille
(the bot's `history` searches it), and never shown: `events.watch` does not stream it, and
`agent.show` leaves it out.

## The events

### `daemon.started`

The daemon is listening.

| Field | |
|---|---|
| `version` | The daemon's full version. |
| `pid` | Its process id. |

### `daemon.stopping`

The daemon stops: it accepts no new connection and closes the existing ones once their
subscribers have this event.

| Field | |
|---|---|
| `reason` | `request` (`flottille daemon stop`), `signal` (`SIGTERM`, `SIGINT`), or `socket` (the socket at its path is gone or is another daemon's: its runtime folder was removed; checked every 2 seconds). |

### `project.added`

A project was registered (`project.add`), or its file appeared in the configuration folder.

| Field | |
|---|---|
| `name` | The project's name. |
| `folder` | Its folder. |

### `project.changed`

The project's file was edited: the daemon noticed it at its next request about projects.

| Field | |
|---|---|
| `name` | The project's name. |
| `folder` | Its folder. |

### `project.work_changed`

`{"project"}`: a piece of the project's work changed since `project.work` was last answered
(`docs/protocol.md`). Said once, then no more until a client reads it again: nothing is followed for
a project no client reads.

### `project.folder_kept`

The project made for another machine's launch that did not start is removed, and its folder is left
where it is: it holds more than what the launch sent (`docs/remote.md`, "Which project"). `project`
its name (the folder's, for one a version before 0.7.4 left), `folder` its path, and `found` the first thing found, by its place in that folder. The user
is told by a notification.

Emitted too, once, when that folder waits to be deleted: `why`, one line in words, takes the place of
`found`. Its disk is not mounted (its parent folder is not there, or is on another disk), or it could not be looked at; it is deleted once it can be, with nothing
to do, and the project may still be listed until then.

### `project.removed`

The project was removed (`project.remove`), or its file is gone. Never its folder: a removal
emits it last, after the events of what it stopped and removed (`agent.ended`, `run.ended`,
`workspace.removed`).

| Field | |
|---|---|
| `name` | The project's name. |

A project already there when the daemon starts is not announced, and a file that cannot be used is
neither a change nor a removal: the project it was stays as it was until the file is fixed or taken
away.

### `provider.changed`

A provider was enabled or disabled through the daemon (`provider.enable`, `provider.disable`).
An edit of `providers.toml` by hand is not announced: it is read again at the next check.

| Field | |
|---|---|
| `name` | The provider's name. |
| `enabled` | Whether it is enabled now. |

### `provider.models_read`

The daemon read a provider's models with no prompt (`docs/agents.md`, "The models"): at its
start, when the provider was enabled, or when its program (path or modification time), the names
of its API keys set or the presence of its sign-in file changed; and when a session's start finds
the list changed (#1076), so that the window's pickers never keep a model the agent dropped. The
window reads the providers again.

| Field | |
|---|---|
| `name` | The provider's name. |

### `provider.models_learning`

The daemon started listing a provider's models (`"learning": true`), or the listing ended,
whatever its outcome (`"learning": false`). The window's agent picker has no effort to say for a
model whose efforts are not known while it lists, and reads the providers again.

| Field | |
|---|---|
| `name` | The provider's name. |
| `learning` | Whether the listing runs. |

### `provider.limits_read`

A session's agent said the usage limits of its provider's account, and they are not those said
before, or the user signed the provider in or out, or removed the account, and those known are gone (`limits` of `provider.list`, `docs/protocol.md`). The window reads the providers again.

| Field | |
|---|---|
| `name` | The provider's name. |

### `provider.limited`, `provider.limit_over`

An account reached its usage limit, or its reset is another one than was said, and the limit is over
(`docs/design.md` §5.9). Said once for all the sessions of the account; the notification centre makes
one row of kind `usage_limit` of the first and resolves it with the second.

| Field | |
|---|---|
| `provider` | The provider's name. |
| `account` | The account's name, empty for a provider that has one. |
| `model` | The model the limit is of: a word of its id (`opus`), or its whole id when that has a `/` (`opencode/big-pickle`, OpenCode's); empty for the whole account's. |
| `since` | When it was first said, ms: the same in both events. |
| `reset_at` | `provider.limited`: when it resets, ms; `null` when it is not known. |
| `title`, `says` | `provider.limited`: what the notification says. |
| `why` | `provider.limit_over`: `the quota reset`, `a session ran`, `its limits were read again`, `signed in again` or `the account was removed`. |

### `provider.checking`

The start check of a provider's bare mode started (`"checking": true`), OpenCode's or Codex's
(`docs/agents.md`, "The start check"), or it ended, whatever it found (`"checking": false`). The window
reads the providers again.

| Field | |
|---|---|
| `name` | The provider's name. |
| `checking` | Whether the check runs. |

### `provider.accounts_changed`

The user added or removed an account of a provider's program, chose the active one or the name one is
shown by, through the daemon (`provider.add_account`, `provider.remove_account`, `provider.set_account`,
`provider.rename_account`). An edit of
`providers.toml` by hand is not announced. The window reads the providers again.

| Field | |
|---|---|
| `provider` | The provider's name. |
| `accounts` | Its accounts, as `provider.list` gives them, without their limits. |

### `provider.new_session_changed`

The user chose what a new session starts on, or no choice, through the daemon
(`provider.set_new_session`). An edit of `providers.toml` by hand is not announced.

| Field | |
|---|---|
| `new_session` | `{"provider", "model"?, "effort"?}`, `model` and `effort` left out for the provider's to propose; `null` when none is chosen. |

### `provider.new_session_mode_changed`

The user chose the mode a session the user starts is in, through the daemon
(`provider.set_new_session_mode`). An edit of `providers.toml` by hand is not announced.

| Field | |
|---|---|
| `mode` | `"ask"`, `"auto"` or `"full"`. |

### `provider.new_session_title_rule_changed`

The user changed how sessions are titled, for every project, through the daemon
(`provider.set_new_session_title_rule`). An edit of `providers.toml` by hand is not announced.

| Field | |
|---|---|
| `title_rule` | The rule, one line, or `null` for none. |

### `provider.judge_changed`

The user chose the Auto judge, or none, through the daemon (`provider.set_judge`), Flottille picked
one for a user who never chose (`"picked": true`), or the user saw the notice of the one picked
(`provider.judge_noticed`). An edit of `providers.toml` by hand is not announced.

| Field | |
|---|---|
| `judge` | `{"provider", "model", "picked"?}`, `model` `null` for the provider's default; `null` when none is chosen. |

### `signin.changed`

A program's own sign-in or sign-out, started from the window, moved (`signin.start`,
`signin.cancel`, `signin.sign_out`; `docs/agents.md`, "Signing in"). It says the program and its
state only: never the address nor the code, and of what the program printed only the last lines
of a failure's error output (`why`), masked, since every event is stored. `signin.list` says the
rest.

| Field | |
|---|---|
| `program` | `claude`, `codex`, `gh`, `glab`, `acli` or `bkt`. |
| `host` | The host it signs in to, `null` for an agent. |
| `account` | The account's name, only when it is one the user added; absent for the first one. |
| `state` | `started`, `signed_in`, `failed`, `cancelled` or `signed_out`. |
| `why` | Only for `failed`: Flottille's own sentence (the exit code, a time passed) and, when the program ended with a code, its last three lines of error output, masked, without any line holding an address, a one-time code or the code the user pasted, a token said after its name masked and an email address masked as an account is (#1529). |

### `judge.changed`

The user edited the Auto judge's guidance, or reset it to the default (`judge.set`,
`judge.reset`). It has no field: `judge.show` says the text.

### `developer.changed`

The user switched the developer mode (`developer.set`, `docs/developer.md`).

| Field | |
|---|---|
| `log` | Whether the log is written now. |

### `developer.reported`

An agent filed a finding about Flottille itself or added an occurrence to one, or a finding was
marked filed (`docs/developer.md`, "The findings").

| Field | |
|---|---|
| `finding` | The finding's number. |
| `new` | Whether the report made the finding (`true`), added an occurrence, or the finding was marked filed (`false`). |

### `update.changed`

What the daemon knows of an update of Flottille changed: a check began or ended, a download
progressed, ended or failed, the check was switched, or a restart was asked once Flottille is idle
(`docs/releases.md`, "Updating"). Its fields are what `update.show` answers (`docs/protocol.md`,
"The update methods").

### `whatsnew.changed`

What is new since the version last run changed: the notes were read (or could not be), or the
user opened the page or dismissed it (`docs/releases.md`, "What's new"). Its fields are what `whatsnew.show`
answers (`docs/protocol.md`, "The what's new methods").

### `appearance.changed`

The user chose the window's appearance (`appearance.set`): every window takes it.

| Field | |
|---|---|
| `theme` | `omarchy` or `flottille`. |
| `shade` | `light` or `dark`. |

### `compaction.changed`

The compaction's settings or guidance changed, or Flottille picked a compactor for a user who
never chose one (`docs/protocol.md`, "The compaction methods"): its data is what
`compaction.show` answers.

### `tool_results.changed`

The user chose the limit above which a tool result is cut (`tool_results.set`,
`docs/tools.md`, "Long results").

| Field | |
|---|---|
| `limit` | The limit in characters, or `"off"` for no cut. |

### `settings.shared_changed`

Values of all machines changed on this machine (changed here, taken from the hub, or dropped with
a device removed), or the machine dropped a value of its own (`docs/remote.md`, "Settings for all
machines"). Each setting's own change is said too, but the judge's.

| Field | |
|---|---|
| `names` | The values' names (`about.name`, `new_session`, `connections`, …). |

### `settings.share_refused`

The hub refused a value of all machines the user changed on this machine, or did not answer in
time, after `about.share` or `settings.share` answered it `sent` (`docs/remote.md`, "Settings for
all machines"): the value stays this machine's, and is given again at the next session to the hub.
The window shows it as a toast: a hub that did not answer is likely to keep it then, a hub that
refused it is not until what it said is fixed and the value changed again. Emitted too, `answered`,
`why` `the hub does not keep it` and `kept_here`, for a value this machine shared while the hub was
out of reach that the hub answering then does not keep (one of before it), once this machine kept
it: the window says `Saved on this machine only`, or that this machine's own value stays.

| Field | |
|---|---|
| `name` | The value's name (`about.name`, `new_session`, …). |
| `why` | The hub's reason, or why it did not answer. |
| `answered` | Whether the hub answered (a refusal), rather than not in time or with its session lost. |
| `kept_here` | For a value the hub does not keep only: `shared` when the value shared became this machine's own (or, emptied, dropped its own), `own` when this machine's own value, changed after it was shared, stays. |

### `sessions.changed`

The user chose after how many days an inactive session is ended, or switched that off
(`sessions.set`, `docs/design.md` §5.7).

| Field | |
|---|---|
| `days` | The days, 1 to 90, or `"off"`. |

### `workspaces_folder.changed`

The user chose where workspaces go (`workspaces_folder.set`, `docs/projects.md`, "Where the
workspaces go"); only the workspaces made afterwards follow it.

| Field | |
|---|---|
| `project` | The project whose own folder changed, `null` for the default of every project. |

### `extension.changed`

The user switched an extension or changed its settings (`extension.set`), globally or in a
project: `extension.list` says what it is now.

| Field | |
|---|---|
| `name` | The extension's (`review`). |
| `project` | The project whose file changed; `null` for `extensions.toml`. |

### `connection.changed`

A connection was declared (and pinned at once), edited, removed, reviewed or accepted, or its server started, stopped
or failed to start (`docs/extensions.md`, "Connections"): `connection.list` says what it is now.

| Field | |
|---|---|
| `name` | The connection's. |
| `state` | `off`, `awaiting review`, `cut off`, `signed out` or `ready`; `null` once it is removed. |
| `running` | Whether its server runs. |
| `why` | Why it failed to start, or what changed when it was cut off; `null` otherwise. |

### `connection.browser`

A browser an agent drives opened, changed (its page, its picture, shown or headless) or closed
(#1691): `connection.browsers` says what it is now.

| Field | |
|---|---|
| `name` | The connection's. |
| `agent` | One of the agents that used it, as every event of a session names one. |
| `session` | Always `default`: the connection's one browser. |
| `open` | `false` once it closed. |
| `listed` | It opened or closed: how many a session's row counts changed. |
| `shown` | Whether its window is on the screen; `null` for a session of its own, whose mode the server does not know. |
| `agents`, `roots` | The agents that used it, and their roots: the sessions it belongs to. |

### `connection.browser_shown`

The browser of a connection was shown or hidden, or its shown window was closed, in the
conversation of each agent that used it (#1691): the agent is told by a delivery of kind `browser`
when the user did it.

| Field | |
|---|---|
| `agent` | The agent whose conversation says it. |
| `name` | The connection's. |
| `session` | Which of its browsers: `default`, its first, or the session an agent named. |
| `by` | `user` or `agent`. |
| `asked` | Whether it was asked to be shown (a switch). |
| `shown` | Whether it is shown now. |
| `why` | Why it runs headless though it was asked to be shown, else `null`. |
| `closed` | `true` when its shown window was closed (by the user, or idle past its timeout), which ended it for the agent too, or when a switch could not start it again. |
| `failed` | `true` when a switch closed it and could not start it again. |

### `connection.cut_off`

The connection's server is no longer what the user accepted (anything agents read changed; a new
version alone is `connection.version_moved`), found as it started or when it said its tools changed: its tool left every session, and the inbox lists it (kind `connections`).

| Field | |
|---|---|
| `name`, `tool` | The connection's name and its tool (`conn_almanac`). |
| `changed` | What changed, a sentence each (`the server is now almanac 1.1.0, not almanac 1.0.0`). |

### `connection.awaiting_review`, `connection.review_waits`, `connection.review_done`

An accepted request of an agent (`docs/extensions.md`, "Connections") left a connection waiting for
the user's review of actions its server announces and nobody read. `connection.awaiting_review`,
the connection's own event, is listed by the inbox (kind `connections`) as `connection.cut_off`
is: `name`, `tool` and `actions` (the new or changed ones). `connection.review_waits`, an event of
the agent that asked, opens the card of its session: `agent`, `name`, `request` (the number of the
request) and `actions`. `connection.review_done`, of the same agent, closes it once the connection
is reviewed, removed or turned off: the same fields and `outcome` (`reviewed`, `left`, or `superseded` when a newer accepted request of the
same agent took its place: the connection has one card and one delivery per agent); the agent is then
told, once, in a `connections` delivery (none for `superseded`).

### `connection.version_moved`

The server started as another version, and nothing agents read changed (its `serverInfo` differs
in `version` alone; the instructions and each action's name, description, schema and annotations
are the same): the pin moved to the new version (the event is stored only if the pin was written),
the settings stay, the connection was not cut off, and the inbox says so (kind `connections`: `almanac 1.0.0 → 1.1.0, nothing changed in what
it gives agents`).

| Field | |
|---|---|
| `name`, `tool` | The connection's name and its tool (`conn_almanac`). |
| `from`, `to` | The version accepted before and the one pinned now, masked and cut. |

### `connection.signed_in`

The sign-in that `connection.login` began ended well: the connection's tokens are in the vault
(`<name>.oauth`), and its server is started with them at the next call or review.

| Field | |
|---|---|
| `name` | The connection's. |

### `connection.sign_in_failed`

The sign-in that `connection.login` began did not end well: the browser did not come back within
five minutes, the authorization server refused, or its answer could not be used.

| Field | |
|---|---|
| `name` | The connection's. |
| `why` | Why, masked. |

### `connection.signed_out`

The connection's authorization server refused to refresh its tokens: they are removed from the
vault, its tool left every session, and the inbox asks the user to sign in again (kind
`connections`).

| Field | |
|---|---|
| `name`, `tool` | The connection's name and its tool. |
| `why` | The authorization server's refusal, masked (`invalid_grant: the grant is not valid`). |

### `connection.tokens_unsaved`

A refresh gave a connection new tokens, and the vault refused them twice: they are kept in the
daemon's memory, and used, until the vault takes them (the next refresh writes them again) or the
daemon stops. The inbox says so (kind `connections`). Said once for as long as they stay unsaved.

| Field | |
|---|---|
| `name` | The connection's. |
| `why` | Why the vault refused, masked. |

### `review.started`, `review.progress`, `review.reported`, `review.failed`, `review.stopped`

A review of a session started, launched or ended a pass, reported, ended without its findings (its
pilot ended or failed first), or was stopped. `agent` is its pilot, so that a client following the session's
tree reads it again.

| Field | |
|---|---|
| `review`, `project`, `session`, `agent` | |
| `round`, `passes` | `review.started`: its round (1 or 2) and the passes it may run. |
| `findings`, `shown`, `changed` | `review.reported`: the findings delivered, those kept (`info` and the others), and what changed in the workspace during it, or `null`. |
| `why` | `review.failed`, and `review.stopped`: who stopped it. |

### `review.finding_changed`

The user marked a finding (`review.finding`).

| Field | |
|---|---|
| `session`, `finding`, `status`, `agent` | `agent` is the pilot of the review that found it. |

### `review.changed`

Review's guidance was saved or reset (`review.set`, `review.reset`).

### `vault.changed`

An entry of the vault was set or removed (`vault.set`, `vault.remove`, `docs/vault.md`). Never a
secret.

| Field | |
|---|---|
| `name` | The entry. |
| `project` | The only project whose agents see it, `null` for every project. |
| `for` | The use it is bound to, `null` for none; absent when it was removed. |
| `removed` | `true` when it was removed; absent when it was set. |

### `key.changed`

A key of one of Flottille's features was set, removed, refused by its service or told once after
the upgrade (`key.set`, `key.remove`, `key.told`, `docs/vault.md`, "Feature keys"). Never a
secret.

| Field | |
|---|---|
| `feature` | The feature (`tracker:<project>`). |
| `removed` | `true` when it was removed; absent otherwise. |

### `vault.asked`, `vault.ask_joined`, `vault.ask_answered`

An agent asked the user to add a vault entry (`vault {action: "ask"}`, `docs/vault.md`, "Asking
the user for an entry"), an event of that agent. `vault.asked` opens the request, numbered by its
`seq`: `agent`, `project` (the agent's), `name`, `why` (the agent's reason), and what prefills the
form of a new entry: `description` (a feature's, else `null`), `url`, `host` (where the secret
goes, the daemon's reading of `url` as a connection's login reads it, in ASCII; `null` without a
`url`), `username`, `for` (the use, or `null`), `every` (every project's entry) and
`takes_username`. `vault.ask_joined` is another
agent's ask while it is open: `agent`, `ask` (the request's number), `project`, `name`, `why`.
`vault.ask_answered`, an event of the agent that opened it, closes it: `ask`, `project`, `name`,
`outcome` (`set` or `dismissed`). Never a secret. A request to follow an address (`docs/follows.md`, "Who
follows") is the same event, its `proposal` `follow` and its `follow` `{"id", "kind", "machine", "on"}`: the
address, `null` for one whose link the user gives, and the machine that reads it, its key and its name, `null` for
this one; `name` is the address's. Its `outcome` is `accepted` or `dismissed`.

### `follow.changed`, `follow.lost`, `follow.back`

A followed address (`docs/follows.md`), by its id, `follow`: never its link. `follow.changed`: it was
added, changed or removed, who follows it changed, or a read found something new; a client reads
`follow.list` or `follow.show` again. A read that found nothing says nothing. `follow.lost`: it answers no
more, `name`, `why` (a code) and `since`; `follow.back`: it answers again, or its link was changed or it was
removed, `name`. The notification centre makes one row of kind `incident` of the first and resolves it with
the second.

### `notifications.changed`

The notification centre changed (`docs/protocol.md`, `notifications.list`): a notification was
added, resolved or marked read, or the old ones were forgotten. A client reads the list again, or
reads on after the last number it saw.

| Field | |
|---|---|
| `ids` | The numbers of the notifications added, resolved or marked read, sorted; empty when only the old ones went. |
| `pruned` | `true` when notifications older than 30 days, or beyond the newest 1,000, were forgotten. |
| `how` | `read` when a client marked them read (`notifications.read`), `kept` when the daemon added or resolved them from the events, or forgot the old. |

### `notifications.settings_changed`

What rings, or when, was changed (`docs/protocol.md`, `notifications.set_settings`). The data is
what `notifications.settings` answers, so that a client draws it without asking again.

### `notification.rang`

A notification of the centre rang while a window is focused and does not show its session
(`docs/design.md`, §11): the daemon sends no system notification, and the focused window draws a
toast of its own. `id` (the notification's number, `notifications.list`), `in` (`window`),
`machine` (`null` for one of this machine; else the machine it comes from, whose number `id` and
`request` are, and which is answered there: it rang here because the user is here), `kind`,
`session` (`<id>@<machine>` for another machine's), `project`, `workspace`, `title`, `excerpt` (masked, as the centre keeps them),
`needs_you`, `request` (the request's number for a request, what Deny answers; `null` for the
others), and `whole`: the call and why the gate held it, one line each and uncut, when they can
be said whole (`docs/design.md`, §11), the toast's text then; `null` otherwise; `question` (the
question's number, for a question) and `event` (the event a bot's message is), `null` for the
others; `offers`, what may be answered from it, as `notifications.list` says it, which the toast
draws; `words`, those of the request said whole, which its Allow gives back; `waited`, how many notifications the quiet hours or Do not disturb held since the
last that rang (`0` for none), which the toast says (`3 new while quiet`); `missed`, how many that
wait for no answer came from that machine while this one was off (`3 new while away`). A notification that
rings with no window focused is sent to the desktop and says
no event. Its sound is played by the daemon in either case.

### `memory.written`

Flottille recorded a new entry of the memory (`docs/protocol.md`, "The memory methods").

| Field | |
|---|---|
| `id` | The entry's id (`M-212`). |
| `project` | Its project; `null` for a bot's own. |
| `scope` | `project` or `bot`; in `memory.changed`, `global` for one the global memory left (`docs/memory.md`, "What was global"). |
| `type` | Its type (`session`, `pull`, `ticket`, `request`, `answer`, or a type of the writer's). |
| `by` | Who wrote it: `"flottille"` for a recorded entry, `"writer"` for one the memory writer filed, `"user"` for the user's. |

### `memory.changed`

An entry of the memory changed: a recorded entry is updated as what it records goes on (a
session that reported, a pull request merged), or the user corrected it.

| Field | |
|---|---|
| `id`, `project`, `scope` | As in `memory.written`; for `moved`, `id` is the id it had, `project` and `scope` where it is now. |
| `change` | `updated`, `replaced` (a decision replaced by another), `edited`, `moved`, `removed`, `pinned` or `unpinned` (the user's), `current` (a replaced entry whose replacer was removed or moved). |
| `by` | `replaced`: the entry that replaces it. |
| `to` | `moved`: its id now. |

### `memory.settings_changed`

The memory was turned on or off, on this machine or in a project (`memory.set`): what is recorded
follows from the events after it. Or the memory writer's model changed.

| Field | |
|---|---|
| `project` | The project whose switch changed; `null` for this machine's. |
| `on` | Whether it is on now. |
| `was` | Whether it was on before. |
| `writer` | Instead of `on` and `was`: the memory writer's model, as `memory.set` chose it. |
| `digest` | Instead of `on` and `was`: the digest's size in tokens, as `memory.set` set it. |
| `keep` | Instead of `on` and `was`: how long the memory keeps its entries, as `memory.set` set it. |

### `memory.noted`

An agent noted something for the memory (`memory {action: "note"}`): kept until the memory writer
files it.

| Field | |
|---|---|
| `note` | Its id (`N-3`). |
| `agent` | The agent that noted it. |
| `project` | Its project. |
| `text` | What it noted, masked. |

### `memory.filed`

The memory writer filed a note in an entry, or dropped it.

| Field | |
|---|---|
| `note`, `agent`, `project` | As in `memory.noted`. |
| `entry` | The entry it was filed in (`M-230`); absent when it was dropped. |
| `how` | `filed` (a new entry) or `updated`. |
| `dropped` | Why it was not kept; absent when it was filed. |

### `memory.writer_waiting`

A batch of notes could not be filed: they wait, none lost.

| Field | |
|---|---|
| `project` | Its project. |
| `notes` | How many notes the batch holds. |
| `why` | Why: no provider ready, a run that failed or ran past its time, notes it left. |

### `memory.type_changed`

A type of the memory was defined, added, edited or retired.

| Field | |
|---|---|
| `name` | Its name. |
| `change` | `defined` (by the memory writer), `added` or `edited` (by the user, `memory.type_set`), `retired`. |

### `memory.cut`

The cut of the memory's retention removed entries of a project or of a bot's own memory
(`docs/memory.md`, "On disk"): said once a cut, so that the window can say how many went.

| Field | |
|---|---|
| `project` | The project; absent for a bot's own memory. |
| `bot` | The bot whose own memory lost them; absent for a project. |
| `aged` | How many went for being older than their days. |
| `over_cap` | How many went for the project being above its entries. |

### `bot.created`

`{"bot", "name", "greeting"}`: a bot was made (`docs/bots.md`). The first event of its conversation.
`greeting` is what a client greets the user with, in its own words and never as the bot's: `{"role": <it has
one>, "scope": "all" | [<project>…], "routine": <the sentence of its role that says how often> | null}`. No
agent is given it. A bot made before 0.8 has none.

### `bot.updated`

`{"bot"}` (the bot, as `bot.show` gives it): its settings changed. `{"machine", "bot"?}`: another machine's list of bots changed; `bot` is the id of the bot
that was made, changed or removed there, when it is one bot, and is left out otherwise.

### `bot.starts_changed`

What a new bot starts with was chosen or set back (`bot.set_starts`, `docs/protocol.md`). `data` is empty:
a client that shows it reads `bot.starts`.

### `bot.state`

`{"bot", "state", "expression", "unread_since", "last"}`, and `machine` for a bot of another machine, with
`quota_changed`, whether what it waits for (`quota` of `bot.list`) is another:
`working`, `at_rest` or `offline`, the expression its face shows and when the
newest message not seen came, whatever the expression, else `null`, and the last thing it said to
the user (`docs/protocol.md`, "The bot
methods"). Said when one
changes: something of the bot's that waits for the user (a question, a request held for them, a
vault entry asked) that comes or is settled, a message of it that comes or is seen, a session it
launched that starts or stops working, ten minutes at rest, change the expression alone. A client that holds the bot
in the same state changes its face alone. Its conversation's events are an agent's
(`agent.message`, `agent.turn_ended`…), their `agent` the bot's id.

### `bot.reaction`

`{"bot", "reaction"}`, and `machine` for a bot of another machine: something of the bot's went well
(`done`) or wrong (`error`), just now (`docs/bots.md`, "Its face"). Its face plays it once, over its
state, for a few seconds (3.4 s and 3.8 s in the window). Two of one bot are thirty seconds apart.
It is a moment and not a state: no answer says it, and a client that reads it late (its `at`) plays
nothing.

### `bot.tidying`

`{"bot", "agent", "tidying", "holds"}` (`agent` the bot's id): the bot starts to tidy its memory, or
no longer does (`docs/bots.md`, "Its compaction"), and `holds`, whether what the user writes waits
for it. Said when one changes, by the bot's machine alone. Its composer says it; its state and its
face do not change. `tidying` of `agent.tree` says the same.

### `bot_task.changed`

`{"bot", "agent", "task"}` (`agent` the bot's id, `task` as `bot.tasks` gives it): the bot added,
moved, attached sessions to, detached sessions from or reopened one of its tasks, a watch of it
was opened or ended (`docs/bots.md`, "Its tasks"), or what it is doing (`doing`) changed.

### `bot_listen.changed`

`{"bot", "agent"}` (`agent` the bot's id): what the bot listens to changed, or something was heard of
it (`docs/bots.md`, "What it listens to"): `bot.listens` gives it as it is now. One that says
something was heard takes the place, in the store, of the last one that did.

### `bot.task_card`, `bot.task_dropped`

Two events of the bot's conversation, beside an agent's: `bot.task_card` `{"task", "title"}`, the
task's card, posted once when work on it starts, which the window draws from the task as it is
now; and `bot.task_dropped` `{"task", "title", "reason", "line"}`, the line that says it was
dropped.

### `bot.date_set`

`{"agent", "wake", "at", "why"}`, in the bot's conversation: the bot set a date, or moved one (`wake` with
`at`, `docs/tools.md`, "Waking later"; one asked in `minutes` says nothing). `wake` is the id it was first
set under (`bot.coming`'s `first`), `at` its hour in milliseconds, `why` its text. The window draws it as a
card, from the date as it is now, while it is still to come (`docs/bots.md`, "What is coming").

### `bot.task_proof`

`{"agent", "kind": "file", "name", "shown"}`, in the bot's conversation: the file kept of a task's
proof that is no link (`docs/bots.md`, "Its tasks"), `name` in the bot's folder, `shown` as it is
called. `agent.file` serves it by this event's number, which the task's `proof_file` says; nothing of
it is drawn in the conversation.

### `bot.took`, `bot.gave_back`, `bot.let_go`

Three events of the conversation of a session a bot attached to its task without having launched it
(`docs/bots.md`, "Its tasks"), on the machine the session runs on: `bot.took` `{"bot", "task",
"before", "led", "line"}`, the bot leads it now, `before` and `led` what led it until then;
`bot.gave_back` `{"bot", "before", "line"}`, the bot let it go. `bot.let_go` `{"bot"}`, never
drawn, says a bot let it go while another bot that took it after led it: nothing changes for the
session, and it is never given back to that bot. `line` is the one line the window
draws: `Ada leads this session now, for its task "Fix the login": its reports and questions go to
Ada.`, `Ada no longer leads this session: it is the user's again.`

### `bot.talked`

A message between two bots (`docs/bots.md`, "Bots between them"), an event of the conversation of
each, on its machine: `{"message", "exchange", "starter", "pair", "n", "since_progress", "since_user", "writer", "from",
"to", "text", "with", "line", "follows", "unread"}`, with `writer_mode` and `answers` in the reader's and `waits` in the writer's. `message` is its id; `exchange` the exchange's, `starter` the id of the bot that started it,
`pair` its name and the other's, `n` the message's place in it, from 1; `from` and `to` the names of
who wrote it and to whom, `text` masked; `with` the id of the other bot. `line` is what the exchange is
folded to, as of this message: `Ada → Grace · 3 messages`. `since_progress` and `since_user` are the
counts that stop it, `writer` the id of who wrote it, `writer_mode` the mode it wrote in, `waits` true
when the reader's machine was off. `unread` is true when what becomes of it is said by `bot.talk_settled`:
it waits to be read until then. `follows` is true when its writer's machine is told it, `answers` when it answers the bot
that started the exchange, and so waits for no answer. A client shows the messages of one
`exchange` as one line, that of the greatest `n`, with the whole under it, in the order of `n`: two
events may come in another order. Never quiet, and it rings nothing.

### `bot.talk_settled`

What became of a `bot.talked`: `{"exchange", "message", "taken", "unread"?, "read"?, "answered"?}`. `taken`
is false when it never reaches its reader (refused there, dropped after 30 days, its writer removed or
set apart, its reader removed before it read it). One that waited for another machine left, in its writer's
conversation: `taken`, with `unread` true when it still waits to be read there. Then, in both conversations:
`read` true as the turn that reads it starts, false when that turn was refused by a usage limit or
failed (it waits to be read again), and `answered` once that turn is over: false when no message went back
and one was to. An answer that comes later has no event but its own `bot.talked`, of a greater `n`.

### `bot.created_by`

An event of the conversation of a bot another bot created (`docs/bots.md`, "The bots it
creates"), its first: `{"by", "line"}`, the creator's name and the line that says it,
`Created by Ada`. Nothing else records who created it.

### `bot.removed`

`{"bot"}`: the bot, its conversation and its settings are gone.

### `bot.hidden_changed`

`{"hidden": [<id>]}`: which bots this machine hides changed (`bot.hide`, `bot.unhide`, or the
removal of a hidden one): the ids of them all, in the order they were hidden, as `bot.hidden` answers
them. Hiding a bot that is hidden already says nothing. It is this machine's view alone: the bots
are as they were, on every machine.

### `routine.changed`

A routine was added, edited, paused, resumed, delayed or removed, or a run of it started
(`docs/protocol.md`, "The routine methods").

| Field | |
|---|---|
| `routine` | The routine as `routine.show` gives it; `{"id", "name"}` alone when it was removed. |
| `run` | The run that started, with its session; absent for any other change. |
| `removed` | `true` when it was removed; absent otherwise. |
| `project` | The routine's project. |

### `routine.ran`

A run of a routine has its outcome: it ended with its result (`something`, `nothing`, or
`goes_on`, its session going on), it was skipped (its last run still ran, it was missed too
long ago, or its event was delivered to the last run's session still open), or it failed (its session ended without its result, or could not start). The
notification centre makes a row of a run with something to say whose routine rings (`rings`
`something`, or `new` when the run's `items` hold one marked `new`), and of a run that could not
start; nothing else rings.

| Field | |
|---|---|
| `routine` | The routine, as `routine.show` gives it. |
| `run` | The run, its `outcome`, `summary`, `why`, `session` and `trigger` (what started a run of an event). |
| `project` | The routine's project. |

### `routine.opened`

The user opened a run's result (`routine.open`): its routine has one result less unread.

| Field | |
|---|---|
| `routine` | `{"id", "name", "running", "unread"}`: what it holds once this result is opened (`routine.list`). |
| `run` | The run, with `opened` true. |
| `project` | The routine's project. |

### `remote.member_added`, `remote.member_removed`, `remote.member_renamed`, `remote.member_role`

The member list this machine checked changed (`docs/remote.md`, "Pairing"), whoever changed it and
whenever this machine heard it: a machine off when it happened says it when it connects to the hub
again. `name`, `fingerprint` and `at` (when this machine heard it, in milliseconds since the Unix
epoch), then: `role` (`runner`, `controller` or `viewer`) and `added_by` (`the hub` for a device
it paired, the name of the member whose signature added it before pair mode) for an addition, which
a client announces as `New device: pixel (control only), added at 18:42 by the hub`; `removed_by`
for a removal (`the hub` for one made on its host); `from` (the name before) and `renamed_by` for a
renaming; `role`, the new one, for a role the hub's host changed. The machine that paired says its
own addition.

### `remote.connected`, `remote.disconnected`

A link to another machine of the user's was made, or ended (`docs/remote.md`, "The transport"):
`name` and `fingerprint` of the machine, and, when it ended, `reason` (`it was removed from the
member list`, for a machine whose member was removed: its link is cut at once).

### `remote.machine_changed`

What this machine knows of another of the user's changed with no link made or ended
(`docs/remote.md`, "The transport"): a try to link failed another way than the last (`name`,
`state`, as `remote.machines` says it, `offline` or `needs an update`, and `reason`), or what a
machine linked offers changed (`name` alone). A try that fails as the last did says nothing.

### `remote.configured`

Remote was turned on or off, or how the phones are told changed (`remote.configure`, `flottille
remote on | off`): `on` and `notify`, as `remote.settings` answers them. A change that changes
nothing says nothing.

### `remote.sessions`

The sessions of another machine, as this machine keeps them, changed (`docs/remote.md`, "One list of
every machine"): `name`, the machine's, and `session` when only what this machine's ghost of that
session says of it changed (its line, what its tree follows), or it went.

### `remote.hub`

The state of this machine's session to the hub, or the reason it gives, changed (`docs/remote.md`,
"The hub"): `state`, as `remote.machines`' `hub` says it (`connected`, `unreachable`, …). The
reason and the time are read there; the event only says that they changed.

### `remote.delivery_dropped`

A message this machine kept for another was dropped (`docs/remote.md`, "Deliveries across
machines"): that machine did not link for 30 days, or it refused the message, or this machine did
not keep it. `machine` (its name), `launch`, `kind` (the delivery's kind, or the tool of a call),
`agent` (the agent there it was for), `kept_at`, `refused` (that machine's reason, or `null`) and
`unkept` (why this machine did not keep it: as many messages wait for that machine as may, or the
delivery is too long; `null` otherwise). The inbox lists it, of kind `dropped`.

### `remote.mode_waiting`, `remote.mode_settled`

An agent of a tree of this machine, on another machine, has not taken the mode its tree is in now
(`docs/remote.md`, "Starting a session on another machine"), and it is over: it took it, its tree is
back in that mode, it ended (a stop kept for that machine counts once taken there), or its machine
was removed. The first: `id` (the notice's), `replaces` (the notice whose place
it takes, or `null`), `machine` (its name), `launch`, `agent` and `title` (the agent there), `mode`
(the one it still has) and `why`: `off` or `slow` (that machine is not linked, or has not answered;
said of an agent left in Full alone), `older` (it runs a Flottille that does not follow),
`refused` (its `reason`), `unstopped` (its stop was dropped after 30 days, and goes once that machine
is back) or `removed` (that machine is no longer the user's: nothing more reaches the
agent, and the second follows at once). The second: the `id` of the notice, `launch` and `agent`. The inbox lists
the first, of kind `dropped`, `resolved` once it is over; the notification centre makes a row of it,
of the same kind, and resolves it with the second.

### `incident.opened`, `incident.resolved`

An outside service's status page listed an incident the daemon did not know open, or no longer
lists one it did (`docs/tools.md`, "An outside service's incident"). `service` (the daemon's key:
`jira`, `bitbucket`, `github`, `anthropic`, `openai`), `name` (whose it is: `Atlassian`) and
`incident`: its `id`, `name`, `status` (Statuspage's word: `investigating`, `identified`,
`monitoring`), `started_at` (ms, or `null`), `excerpt` (`<name> · <status> since 09:57`) and
`link`, its page. The notification centre makes a row of kind `incident` of the first and resolves
it with the second. A page that does not answer changes nothing.

### `forge.limited`, `forge.limit_over`

Reads wait for GitHub's limit, and nothing waits for it any more (`docs/forges.md`, "GitHub's
limit"): `forge` (`github`), `since` (when its notice was first shown, ms: the same for a limit that
grows or comes back within the hour), `until` (the reset, ms) and `title` (`GitHub's limit is reached
until 22:40`). The first is said again when what it says changes. The notification centre makes one
row of kind `limit` of a `since`, which says the last `title`, and resolves it with the second.

### `tunnel.opened`, `tunnel.closed`

A tunnel to a run's port of another machine opened, or ended (`docs/remote.md`, "Tunnels"). Said by
both machines: the one that carries it (where the local port is) with `machine`, the one that
serves it with `device`, the name of the member whose client asked.

| Field | |
|---|---|
| `tunnel` | The tunnel's id. |
| `run` | The run whose port it carries. |
| `port` | That port, on the machine of the run. |
| `machine` | The carrying machine's side: the machine of the run. |
| `local_port` | The carrying machine's side: the port it listens on, on `127.0.0.1`. |
| `device` | The serving machine's side: the member that opened it. |
| `sign_in` | The carrying machine's side: the connection whose sign-in's redirect it carries, instead of a run's port (`run` is empty then). |
| `reason` | `tunnel.closed` only: why (`run r1 ended`, `closed by the user`, `the link to server was lost`, `its client left`, `the sign-in of notes ended: signed in`). |
| `signed_in` | `tunnel.closed` of a sign-in's tunnel only, on the carrying machine: whether the sign-in it carried signed in. |

### `workspace.created`

A workspace was written, before anything is made on disk (`docs/workspaces.md`). Every event of a
workspace has `project` and `workspace` (its name).

| Field | |
|---|---|
| `project` | The project's name. |
| `workspace` | The workspace's name. |
| `branch` | Its branch. |
| `folder` | Its folder. |
| `repositories` | Each `{"path", "base"}`, as in a workspace (`docs/protocol.md`). |

### `workspace.step_started`

A step of the preparation started.

| Field | |
|---|---|
| `project`, `workspace` | |
| `position` | The step's place, from 0. |
| `kind` | `worktree`, `copy`, `link`, `root_entries` or `run`. |
| `repository` | Where it is done, `null` for the workspace folder. |
| `doing` | A command-like description of it. |

### `workspace.step_done`, `workspace.step_skipped`, `workspace.step_failed`

The step ended: done, skipped (its repository is not in the workspace), or failed. The same fields
as `workspace.step_started`, and `duration_ms`, how long the step took (a monotonic clock's), and,
for a failure, `output`: its last lines, masked. A failure stops the preparation.

### `workspace.ready`

Every step is done or skipped.

| Field | |
|---|---|
| `project`, `workspace` | |
| `total_ms` | From the request that made the workspace to now, in milliseconds. |
| `slowest` | The three parts of the making that took longest, longest first: `{"kind", "repository", "doing", "duration_ms"}`, with `position` for a step. `kind` is a step's, or `fetch` for a repository's fetch (`docs/workspaces.md`, "How long it took"). |

### `workspace.resumed`

Steps were put back to pending to be done again (`workspace prepare`, or the daemon starting while
a workspace was preparing).

| Field | |
|---|---|
| `project`, `workspace` | |
| `redone` | Done steps whose result is gone from the disk. |
| `retried` | Failed or running steps. |

### `workspace.forge`

What the forges say of the workspace changed: a pull request, its state or its checks, or what
stops them being read ([`forges.md`](forges.md)). Its data is the whole state, as
`workspace.forge` answers it (`docs/protocol.md`), `project` and `workspace` included. A first read
that finds no forge says nothing.

### `workspace.ticket`

The workspace was linked to a ticket, or unlinked ([`tickets.md`](tickets.md)).

| Field | |
|---|---|
| `project`, `workspace` | |
| `ticket` | `#123` or `ABC-123`; `null` when unlinked. |

### `workspace.changed`

Every worktree made of the workspace is on one branch other than the recorded one (a `git switch`
in it, or `workspace.rename_branch`), and the record took it ([`workspaces.md`](workspaces.md),
"The branch").

| Field | |
|---|---|
| `project`, `workspace` | |
| `branch` | The branch it is on now. |
| `was` | The branch recorded before. |

### `workspace.base_changed`

The base of one repository of the workspace moved: its pull request was moved onto another
branch on the forge, by the workspace's own `forge edit` or by hand (followed when its merge is
asked), or its base branch is gone from the forge and the workspace goes where it went, else into
the project's base branch ([`forges.md`](forges.md), "A workspace's base").

| Field | |
|---|---|
| `project`, `workspace` | |
| `repository` | The repository's path in the project. |
| `base` | The base now. |
| `was` | The base recorded before. |
| `why` | One line, in words. |

### `workspace.removed`

The workspace's worktrees, folder and record are gone. Its local branches whose work landed are
deleted after it, which the answer to `workspace.remove` says, not an event. With `left`, its folder, it was
forgotten without its disk, which is not mounted: its files stay there.

| Field | |
|---|---|
| `project`, `workspace` | |
| `teardown` | Each teardown step chosen, `{label, outcome, output?}`: `done`, `skipped` (the workspace has none of its repositories), or `failed` with the end of its output, the removal having gone on (`docs/projects.md`, "The teardown"). Absent when none ran. |

### `workspace.removal_failed`

The removal of a workspace that went on after its answer, or after a restart of the daemon, did not
finish: the workspace is still listed, and its removal may be asked again. Emitted too when a removal
finished after a restart is still deleting its folder after 30 min, or waits for the disk of its folder,
which is not mounted (`agent` is then `null`: the user is told, the agent that asked by a delivery too): `why`
then says that it goes on, and nothing has to be asked.

| Field | |
|---|---|
| `project`, `workspace` | |
| `agent` | The agent that asked for it, told by a delivery; `null` when the user asked, or when that agent has ended: the user is told by a notification. |
| `why` | One line, in words. |

### The events of an item

What a round of the items found changed on a pull request or a ticket ([`items.md`](items.md)).
Every one has the item's identity and what it is now; a source's first round emits none.

| Field | |
|---|---|
| `project`, `kind` (`pull`, `ticket`), `source` (`github`, `bitbucket`, `jira`), `repository` (empty for Jira), `key` | |
| `title`, `state`, `url` | As read now. |

#### `item.opened`

An item not stored before.

#### `item.changed`

| Field | |
|---|---|
| `fields` | The name of each field that changed: those of `changes`, and `description`, `discussion` (a comment edited or deleted: a new comment or review has its own event) and `checks` (one of them moved while others still run: their end has its own event), whose texts it does not carry. A description or a discussion never read before is no change. |
| `changes` | Each short field that changed, `{"from", "to"}`: `state` (a reopening; a merge and a close have their own events), `title`, `assignees`, `labels`, `status` (Jira's). `{}` when none did. |

#### `item.commented`, `item.reviewed`

More comments, or more reviews or another review decision (Bitbucket: a reviewer's verdict),
than stored.

| Field | |
|---|---|
| `comments` (`item.commented`), `reviews` (`item.reviewed`) | The newest, five at most: `{author, bot, by_agent, state, excerpt}`, `by_agent` when an agent of Flottille posted it (`forges.md`, "What Flottille posts is recorded"). |
| `review`, `reviewers` (`item.reviewed`) | The decision now; Bitbucket's reviewers and their verdicts. |
| `verdicts` (`item.reviewed`, Bitbucket) | The reviewers whose verdict is new, `{name, state}`, none `pending`: what a subscription to `review` is told. |

#### `item.approved`

A pull request's review decision became approved, from any other state (`item.reviewed` comes
with it): GitHub's `reviewDecision` turned `APPROVED`; on Bitbucket every reviewer approved and
none asks for changes (a pull request with no reviewer never). Judged against the decision stored
before the round: one read approved again, or a decision never read before, is no event, nor is a
pull request merged or closed by the same round.

| Field | |
|---|---|
| `review` | `approved`. |
| `by` | Who approved: Bitbucket's reviewers who approved; GitHub's authors whose last review that counts (not a comment) is an approval. |

#### `item.checks`

A pull request's checks ended: none runs now, and one was running, or its head commit moved, or it
had none when it was last read.

| Field | |
|---|---|
| `checks` | `passing` or `failing`, as one mark. |
| `ended` | The checks that ended, `{name, state}`: those that were running, or all of them after a push or when it had none. |

#### `item.merged`, `item.closed`

The pull request was merged; the pull request, the issue or the work item (its status in the
done category) was closed.

| Field | |
|---|---|
| `actor` | Who did it, when a round read it (`docs/items.md`, "Who did it"): `{name, bot, you}`, `{"agent": "bench", …}` (one of Flottille's agents made it, as its record of what its tools wrote says; the rest is what the tracker said), or `{"unknown": true}`; absent when no one was asked (an item no subscription waits for, a live read). |

`item.changed` carries the same `actor` inside each of its `changes` that someone makes (`state`,
`status`, `assignees`).

#### `items.forgotten`

The items of a source went from the store: the project no longer declares it (a repository's
forge or the tracker unset, a repository removed), or the project was removed. One per project
and source, at the sweep that forgets them.

| Field | |
|---|---|
| `project`, `kind` (`pull`, `ticket`), `source` (`github`, `bitbucket`, `jira`), `repository` (empty for Jira) | The source. |
| `items` | How many went. |

### The events of an agent

Every event of an agent has `agent`, its id (`docs/agents.md`), and is part of its conversation
(`agent.show`). The events made from what the agent sends also have `replay`, always false: what a
`session/load` replays is not stored again (`docs/agents.md`, "The conversation").

#### `agent.created`

An agent was written, before its process starts.

| Field | |
|---|---|
| `agent` | Its id. |
| `project` | Its project. |
| `workspace` | Its workspace, `null` for the project folder. |
| `folder` | Where it works. |
| `provider` | `claude`. |
| `model` | The model asked, `null` for the agent's default. |
| `role` | `lead` or `worker`. |
| `parent` | The agent that launched it, `null` for a root. |
| `depth` | 0 for a root, its parent's plus one for a child. |
| `title` | Its task's title, `null` for a root. |
| `led_by` | The agent that leads it, as `agent.list` says it: `null` for a session no agent leads (a child, the user's own, one handed to the user). |
| `routine` | The routine whose run it is, by its id (`agent.list`'s `routine`); `null` for any other agent. |

#### `agent.moved`

The agent removed its own workspace and works in the project folder (`main`) now: the same
session, written with `workspace.removed` in one transaction, just after it
([`tools.md`](tools.md), "The workspace"); alone, before it, when that removal waits for a disk that is not
mounted.

| Field | |
|---|---|
| `agent`, `project` | |
| `from` | The workspace it worked in. |
| `to` | `null`: the project folder. |
| `folder` | Where it works now. |

#### `agent.started`

Its process runs and its session is open, its options set.

| Field | |
|---|---|
| `agent` | |
| `pid` | The agent's process id (the Claude bridge's). |
| `opened` | `new`, `resumed` or `loaded`. |
| `native_id` | The ACP session id. |
| `agent_version` | The agent's name and version, as its `initialize` gives them (`flottille-claude-bridge` and Flottille's version). |
| `taken` | `{"model", "effort", "mode"}`: what the agent took. |

#### `agent.prompted`

A turn starts with this message.

| Field | |
|---|---|
| `agent` | |
| `text` | The message. |
| `images` | The names of the images that went with it, when some did (`agent.image` gives each back), in the order of their markers in `text` (`[Image N: <name>]`, `docs/protocol.md` `agent.send`): the agent read each one right after its marker. An image that did not go is said in `text` instead. A long pasted text is a marker too (`[Pasted text N: <name> · <bytes> bytes · read it at <path>]`): the file is in the agent's folder, and `agent.image` gives it back by the name the path ends in. Those of what is only given again (a brief after a compaction, a turn that was cut) are left out: the message they were sent with named them. |
| `delivery_images` | Beside `images`: which delivery each image came with, one list of names per delivery of `text`, in order (empty for one that has none). An event written before it was kept has none: the markers of each delivery say how many of `images`, in order, are its own. A message given again under the id it had (its turn failed), or a first message given again as `brief-<agent>-<epoch>`, is the same message: a conversation shows it once. |
| `deliveries` | The ids of the deliveries the message is made of, in order: one per delivery of `text` (the id `agent.send` answered for a message of the user). An event written before it was kept has none. A delivery that only gives a new session the conversation again after a compaction (its brief, the summary, the latest messages, or the handoff) has an id ending in `-replay` (`brief-<agent>-<epoch>-replay`): it is part of the compaction, not something anyone said, and a reader that shows what was sent leaves its section of `text` out. |
| `shown_title` | The title its session is shown with from this turn on (`docs/tools.md`, "The session's title"), masked: for a session that was given none, once one of its messages says its work. Left out otherwise, and by a daemon of before #2502. |
| `typed` | When a delivery of the message used commands (`docs/commands.md`) or quoted passages (`docs/protocol.md`, `agent.send`): one entry per delivery of `text`, in order, `{"text", "commands", "quotes"?}` for one that did (what was typed, masked, the names of the commands in the order of their first use, empty when it used none, and the passages it quoted, each `{"text", "answer"?, "from"?}`, masked, which `text` of the event holds as block quotes before the typed text), `null` for the others. Left out when none did; an event written before it was kept has none. |

#### `agent.user_message`, `agent.message`, `agent.thought`

A piece of text of the user (seen in a replay), of the agent's reply, or of its thinking, as it
streams: the pieces of one reply follow each other. The pieces of a reply are the daemon's, not
the provider's: it masks the reply whole and keeps what is settled, at most 2,000 characters a
piece (`docs/agents.md` "The conversation").

| Field | |
|---|---|
| `agent`, `replay` | |
| `text` | The piece, cut at 64 KiB (`‹+N chars›` says how much was left out). |
| `message_id` | Of `agent.message`, when the source gives one (ACP's `messageId`; Codex's item id; the API message's id for Claude): the pieces that share it are one message, another id starts another. |

#### `agent.tool_call`

A tool call the agent makes, or a change of one (`update`).

| Field | |
|---|---|
| `agent`, `replay` | |
| `id` | The call's id. |
| `update` | False when the call appears, true for a change of it. |
| `title`, `kind`, `status`, `locations`, `content`, `raw_input`, `raw_output` | As the agent sent them, each only when it did; `status` is `pending`, `in_progress`, `completed` or `failed`. |

#### `agent.compacting`

Flottille's compaction of the agent began (`docs/design.md` §5.8): the compactor was started, or
the agent was asked for its handoff. The window shows a step that runs from it, until
`agent.compacted` or `agent.compaction_failed` ends it. The agent's CLI compacting on its own
says nothing before: only `agent.compacted`.

| Field | |
|---|---|
| `agent` | |
| `source` | `compactor`, or `agent` when it writes its own handoff (`summary = "agent"`). |
| `before` | The tokens of the context in use, as the last `agent.usage` said. |

#### `agent.compacted`

The agent's context was compacted: by its own CLI, or by Flottille (`docs/design.md` §5.8), whose
compactor summarised it before the agent went on in a new session.

| Field | |
|---|---|
| `agent`, `replay` | |
| `by` | `flottille` when Flottille compacted it; absent for the CLI's own compaction. |
| `before` | Flottille's only: the tokens of the context in use before, as the last `agent.usage` said. |
| `after` | Flottille's only: the tokens of what the new session starts with (the brief, the summary and the messages kept), counted as 4 characters a token. |
| `summary` | Flottille's only: the summary the compactor wrote, or the handoff the agent wrote; `null` when the agent's handoff is missing. |
| `source` | Flottille's only: `compactor`, `agent` when the agent wrote its own handoff (`summary = "agent"`), or `bot` for a bot's checkpoint (`docs/bots.md`, "Its compaction": the event is `quiet`, never shown). |
| `missing` | `true` when the agent was asked for its handoff and it failed: the new session started from Flottille's state and the user's last message. Absent otherwise. |

#### `agent.cache_expired`

The prompt cache of the agent, at rest, expired, and its context is past the minimum size of the
compaction around the expiry (`docs/design.md` §5.8, 6): the composer's toolbar's **Compact**
control is enabled until the agent's next turn or compaction. Said once per expiry.

| Field | |
|---|---|
| `agent` | |
| `compact` | The setting `after_expiry` when it was said: whether the chip starts ticked. |

#### `agent.quota`

An agent's wait for its account's usage limit began, changed or ended (`docs/design.md` §5.9).

| Field | |
|---|---|
| `agent` | |
| `limited` | `true` while it waits; `false` once the wait ended. |
| `reset_at` | While it waits: the reset, in milliseconds since the epoch; `null` when it is not known. |
| `resume` | While it waits: the user's choice for this session, `null` to follow the setting. |
| `limited_at` | While it waits: when the provider said it. |
| `again_at` | While it waits: when it tries again, for one refused alone, by no limit of its account's; else `null`. |
| `why` | Once it ended: `the user wrote`, `a turn ran`, `resumed` (it was let go, and waits again if it is refused), `the quota reset` or `its account changed`. |

#### `agent.account_pending`

The user chose where the session runs next (`agent.account`), or gave it up. It goes there at once at its usage limit,
else with its next turn (`docs/agents.md`, "A change of account"). A bot's is in its settings, and has no event.

| Field | |
|---|---|
| `agent` | |
| `provider`, `account` | Where; `account` empty for a provider that has one. `null` once given up. |
| `on` | The same as the user reads it: `Claude · home`. `null` once given up. |
| `why` | Why it is not there yet, when its place could not be read. Absent otherwise. |

#### `agent.account_changed`

The session runs somewhere else from now on, in a new session of that provider; or, just before its `agent.ended` or
`agent.failed`, it is back where it ran, whose session it has again: it ended before the new one was told anything.

| Field | |
|---|---|
| `agent` | |
| `provider`, `account`, `on` | Where, as above. |
| `from` | Where it ran, as the user reads it. |

#### `agent.compaction_failed`

Flottille's compaction of the agent failed, and changed nothing: the agent goes on in its
session, and its CLI's own compaction stays. A failed handoff of an agent that writes its own
(`source` `agent`) is said the same way, and its new session starts all the same, without it
(`agent.compacted` with `missing`).

`given_up` is `true` when nothing failed: the user chose otherwise while the summary for a change of account was written, or its new
place cannot run after all; `reason` says it (`you stayed on Claude`).

| Field | |
|---|---|
| `agent` | |
| `used` | The tokens of the context in use when it started, as the last `agent.usage` said: Flottille compacts by itself again only past this size plus a tenth of the window. |
| `reason` | Why: the compactor failed or was silent, its summary was cut off by its length, tried to call a tool, or was not smaller than what it replaces; a bot's memory-first turn ended otherwise than well, wrote no checkpoint, or its process died. |
| `source` | `bot` for a bot's compaction (`quiet`, never shown); `agent` for a handoff; absent for the compactor's. |

#### `agent.compaction_cut`

What the user wrote to a bot cut its memory-first turn (`docs/bots.md`, "Its compaction"): it starts
again once they are quiet. `quiet`, never shown.

| Field | |
|---|---|
| `agent` | |
| `delivery` | The message that asked for the turn. |
| `used` | The tokens of the context in use when it started. |
| `source` | `bot`. |

#### `agent.plan`, `agent.usage`, `agent.mode_changed`, `agent.options_changed`

The agent's plan (`entries`), its context use (`used` and `size` in tokens, `cost`), its mode
(`mode`), its options (`options`, as ACP gives them: the agent's own announcement; a change of
model or effort the user asked is `agent.options_taken`). Each with `agent` and `replay`.

`agent.usage` comes during a turn, after an answer of the agent and at most once a second, and at
its end. Its `used` is always a number; `size` is `null` while no one knows the context window yet
(Claude Code gives it with the end of a turn only: before the session's first `result` the update
carries `used` alone; the bridge's `usage_update` says a `size` of 0, which the event turns into `null`). The daemon fills in the last `size` the agent reported when its process
says none, so a process started again after a release keeps the window, as long as the model is
the same: `agent.usage` carries the `model` the agent's process runs, and a window reported for
another model is not carried over.

#### `agent.provider_wait`, `agent.provider_limit`, `agent.provider_error`

The provider makes the agent wait, refuses it for a limit, or fails its turn for another reason
once its retries are spent (`message`, when it says one). Each with `agent` and `replay`. A limit
or an error ends the turn (`agent.turn_ended`): the agent lives on and takes the next message.
`agent.provider_limit` carries `reset_at` when the agent said a usage limit by itself (OpenCode's):
when it resets, ms, `null` when it is not known. Without it, the words are read (`docs/design.md`
§5.9).

#### `agent.permission_answered`

The agent asked its own permission for a tool, answered at once.

| Field | |
|---|---|
| `agent`, `replay` | |
| `tool` | The tool's name. |
| `allowed` | True for one of the agent's Flottille tools, false for anything else. |

#### `agent.tool_served`

Flottille's MCP server answered one of the agent's tool calls (`docs/tools.md`). A sign of
activity.

| Field | |
|---|---|
| `agent` | |
| `tool` | The tool's name, without the `mcp__flottille__` prefix. |
| `call_key` | The call's key (`claudecode/toolUseId`), `null` when the call had none. |
| `arguments` | The arguments, every text masked, then cut at 500 characters: no part of a secret is left by the cut. The `brief` of an `agent_launch` that makes its agent's workspace (`new_workspace`, `machine`) is left out, its length said as a cut says it (`‹+N chars›`; `docs/tools.md`, "The gate"). |
| `gate` | The gate's verdict on the call: `allow` (harmless, or allowed by the user), `judged` (to judge, allowed by the judge in Auto), `full` (to judge or base, allowed by Full mode), `deny` or `ask`; `null` for a call refused before it, because the agent has no such tool. |
| `judgement` | The judge's verdict when one was asked, `{"by", "verdict", "reason"}` (`docs/protocol.md`, `approval.list`); else `null`. |
| `outcome` | `ok`, `refused`, `failed`, or `held` for a call the gate held (`docs/tools.md`, "The gate"). |
| `unknown` | Only beside `failed`, `true`: a write to a forge or a tracker that was cut off, which may have been done (`docs/forges.md`, "A write cut off"). |
| `input_refused` | Only on a `refused` call whose input broke the tool's own rule before anything ran (arguments that do not fit its schema, a detail it has none of, a session title of two words): `true`. Said by the daemon, never guessed from the text; a refusal of the gate, of the user or of the state of things (a workspace that is gone, a title the user named) carries none. The window counts such a call as retried, not failed, when a call of the same tool passes later in the same turn. |
| `duration_ms` | How long it took. |
| `request` | For a call the user allowed, performed once they did: the request's number; else `null`. |
| `link` | Only for a `forge` `run` that was done and whose answer gave the run's link: that link. |
| `pictures` | Only when a result carried images the agent was given (a connection's, an image file `fs_read` opened, an image page `web` read): their names, in order, which `agent.image` gives back (`docs/extensions.md`, "Connections"). The bytes are in the agent's folder of images, never in the event. |
| `cut` | Only when the result was cut at the source (`docs/tools.md`, "Long results"): `{"result", "chars", "left_out"}`, the id the whole text is read by, its length and how many characters the agent was not shown. |
| `read_in` | Only on a bot's call that takes a path of a project (`fs_read`, `fs_list`, `search`, `web` `show_link`): `{"root", "home"}`, the folder its path is relative to and the home its `~` is, with `machine` and `key` when it was played on another machine. It says where a path of the bot's message is (`docs/tools.md`, "A path in the message"). |
| `shown` | Only on a `show_link` of an agent of another machine: the number of its `agent.shown_elsewhere`. |
| `setup` | Only on a `tickets` `log_time`, `worklog_edit`, `worklog_delete` or `worklogs` that was refused for want of the project's tracker key (none set, or one with no account): `time_logging` (the value keeps its name though the key serves more than worklogs: the window calls it Jira API access). The window says it in the conversation, with a button to the project's Settings, Tracker (`docs/tickets.md`, "Logging time"). |

#### `agent.link_shown`

The agent handed the user a link (`web` `show_link`, `docs/tools.md`, "Showing a link"). Nothing
was opened: the window turns it into a toast with an Open button and a line of a card in the
conversation (links shown in a row are one card and one toast, `docs/tools.md`, "Showing a
link"), and the user's click opens it with the system's default handler. The event carries
nothing to tell a row apart: the window makes the rows from the events in order.

| Field | |
|---|---|
| `agent` | |
| `kind` | `url`, `file` for a file, or `folder` for a folder (opened in the file manager). |
| `target` | What Open opens: the `http(s)` URL as the agent gave it, or the file's or the folder's absolute real path. |
| `title` | The few words the agent gave, masked; `null` when it gave none. |
| `host` | The URL's host; `null` for a file or a folder. |
| `shown` | Only for a file or a folder: its path as the place shows it, relative to the place inside it, `~/…` or absolute outside. |
| `dev`, `ino` | Only for a file or a folder: the device and inode of what the checks were made on, a file opened without following a link: one file written several ways in a message is one event. `agent.file` no longer compares them: a document edited since is sent as it is now. |
| `program` | `true` for a file a desktop would run (an execute bit, an extension a desktop runs): Open shows it selected in its folder and never runs it. Absent otherwise. |
| `machine` | Only for a file or a folder of another machine than the agent's (a bot's, in a project of that machine, `docs/tools.md`, "Showing a link"): its name. `target` is a path there. |
| `there` | With `machine`: `{"key", "shown"}`, that machine's key and the number of its `agent.shown_elsewhere`, by which this machine asks it for the file. A client asks this machine, with `agent.file` and this event's number. |

#### `agent.shown_elsewhere`

A file or a folder of this machine that an agent of another machine showed, or wrote the path of
in its message, kept for that machine to be served the file by (`docs/remote.md`, "A file an agent
showed"). Its agent is the caller's stand-in here; nothing is shown to the user of it on this
machine: the agent's own machine says it, in its conversation. Its fields are those of
`agent.link_shown` or `agent.path_shown` that say the file, and `masked`, the project it was read
in, on a file given as the proof of a bot's task: its text is served masked as a read there is.

#### `agent.picture_shown`

A picture the agent wrote in its message as `![alt](path)` (`docs/tools.md`, "A picture in the
message"), checked once the message ended and said before the turn's end, one event per file (or
per source refused; the sources past the 20th of a message share one). The
window draws it at its place in the text, read with `agent.file`; nothing of the picture is in
the event but where it is.

| Field | |
|---|---|
| `agent` | |
| `src`, `alt` | The first source that leads to it and its alt text, as the message wrote them. |
| `sources` | Every source of the message that leads to it, `src` first. |
| `kind` | `file` when it is shown. |
| `target`, `shown`, `dev`, `ino` | As in `agent.link_shown`, when it is shown; `dev` and `ino` are read from the file opened for the checks. |
| `size`, `width`, `height` | Its size in bytes and in pixels, when it is shown. |
| `refused` | Why it is not shown (outside the place, a program, too large, no picture, an address); no `target` then. |

#### `agent.path_shown`

A path of a file or a folder the agent wrote in its message (`docs/tools.md`, "A path in the
message"), checked once the message ended and said before the turn's end, one event per file or
folder it may show. A path written alone that is not one says nothing; a Markdown link to a path
is said either way, with `refused` when it opens nothing. Every client makes its sources links; a
file is read with `agent.file`, and nothing of it is in the event but where it is.

| Field | |
|---|---|
| `agent` | |
| `src` | The first source that leads to it, as the message wrote it (`file:///w/out/report.html`, `~/app/src/main.rs:12`). |
| `sources` | Every source of the message that leads to it, `src` first. |
| `kind` | `file` or `folder`; absent when it is refused. |
| `target`, `shown`, `dev`, `ino`, `program`, `machine`, `there` | As in `agent.link_shown`; `dev` and `ino` are read from the file opened for the checks. |
| `size` | A file's size in bytes. |
| `line` | The line `src` names (`:12`, or a Markdown link's `#L12`), or `null`. |
| `fragment` | Only for a Markdown link with an anchor after its path (`/w/mock.html#screen-2`): the anchor, no part of the file's name, at which an HTML file opens. |
| `refused` | Only for a Markdown link that opens nothing: why, which a click says (`~/brief.md is outside what this agent may show`); no `target` then, and nothing is served. |

#### `agent.tools_changed`

The agent was given the tools its role has now: its project declared or dropped a forge or a
tracker, or its process starts on a version whose tools differ from those it was made with
(`docs/tools.md`, "When the tools change").

| Field | |
|---|---|
| `agent` | |
| `added`, `removed` | The tools' names, without their prefix, sorted. |

#### `agent.tools_reload`

A reload of the agent's tools waits for its next process (`pending: true`, `agent.reload_tools`),
or no longer (`pending: false`): the next process took it and was given the tools its role has
now, or the agent ended first. Like `agent.tools_outdated`, it is no sign of activity.

| Field | |
|---|---|
| `agent` | |
| `pending` | |

#### `agent.tools_outdated`

The agent's running session runs an older list of tools than its role has (`outdated: true`):
told the list changed, it called a tool without listing them again while it held another list,
or its agent cannot take new tools while it runs and its list is not the one its process started
with. `outdated: false` once it listed them, once its list is back to the one it holds, or once
its process ended.

| Field | |
|---|---|
| `agent` | |
| `outdated` | |

#### `approval.requested`

The gate held one of the agent's calls: a request was written (`docs/tools.md`, "The gate"). Sent
again, with the same number, for a request the user allowed whose call would do something else by
then: nothing was done, and it waits for them again as this event says it.

| Field | |
|---|---|
| `number` | The request's number, counted across every agent. |
| `agent` | The agent that asked. |
| `call_key` | The call's key, `null` when it had none. |
| `tool` | |
| `call` | The arguments, every text cut at 500 characters and masked. The brief of a launch that makes its agent's workspace is left out here and in `says`, its length said as a cut says it (`‹+N chars›`) and counted in `cut`: `approval.list` and `approval.show` give it. |
| `reasons` | Why it was held, one sentence each, masked. |
| `class` | `judge` or `base` (`docs/tools.md`, "The gate"). |
| `kind` | `call`, or `action` (a change of the project an agent asked for) (`docs/protocol.md`). |
| `says` | What it does, in words, one sentence each; empty for a `call`. |
| `judgement` | The judge's verdict when one was asked in Auto (it asked, or failed); else `null`. |
| `deed` | What it does, as Flottille states it (`docs/protocol.md`, "A request's deed"). |
| `held_by` | `user`, or the id of the agent that holds it. |
| `forwards`, `state`, `decision`, `created_at`, `decided_at` | As in `approval.list` (`docs/protocol.md`). |
| `routine` | Present on a request of a run a bot leads: the routine it is asked for, `{"id", "name"}`. |

#### `approval.forwarded`

The agent that held the request passed it up, with one sentence of why.

| Field | |
|---|---|
| `number` | |
| `agent` | The agent that asked. |
| `by` | The agent that forwarded it. |
| `why` | Its sentence. |
| `held_by` | Who holds it now: `user`, or the agent's parent. |

#### `approval.reworded`

A request that waits says what it does in other words: a workspace's removal whose card an older
Flottille made (`docs/workspaces.md`, "What a removal says it would lose"). A client reads it again.

| Field | Meaning |
|---|---|
| `number` | The request's number. |
| `agent` | The agent that asked. |

#### `approval.cancelled`

The request was never answered: the agent that asked, or the one that held it, ended, or the
agent that asked removed its own workspace and works in `main` now (written with
`agent.moved`). It is no longer pending, so the user never sees it.

| Field | |
|---|---|
| `number` | |
| `agent` | The agent that asked. |
| `held_by` | Who held it: `user`, or an agent's id. |
| `why` | Which agent ended, and how; or which agent moved, from which workspace. |

#### `approval.decided`

The user answered the request, or the agent that held it denied it.

| Field | |
|---|---|
| `number` | |
| `agent` | The agent that asked. |
| `decision` | `deny` or `once`. |
| `by` | `user`, or the id of the agent that denied it (`approval_answer`). |

#### `approval.settled`

The request's answer was stored as the agent's `approval` delivery: at once for a denial, once
it was performed for an allowed request.

| Field | |
|---|---|
| `number` | |
| `agent` | |
| `outcome` | `done`, `failed`, `not_executed` (refused), `refused` (denied by the user), or `interrupted` (a daemon stopped while it performed it). |
| `unknown` | Only beside `failed`, `true`: a write that was cut off, which may have been done (`docs/forges.md`, "A write cut off"). |
| `delivery` | The delivery's id, `approval-<number>`. |

#### `agent.turn_ended`

| Field | |
|---|---|
| `agent` | |
| `stop_reason` | `end_turn`, `max_tokens`, `max_turn_requests`, `refusal`, `cancelled`, `interrupted` when its process died during the turn, or `failed` when the agent failed the prompt for a reason that leaves its session usable (`docs/agents.md`, "A failed turn"). |
| `usage` | The turn's token counts when the agent gave them, else `null`. |

#### `agent.requests_said`

The requests of the session's tree that wait for the user were said to its leads in a wake, up to
`upto` (`docs/tools.md`, "Following a session"): the next wake says only those that reached the
user after that event, whatever ended the turns between. No sign of activity.

| Field | |
|---|---|
| `agent` | |
| `upto` | The `seq` of the last event that gave one of them to the user: a request made, its last forward to the user, a vault ask or its join. |

#### `agent.questions_said`

The questions the session asked its pilot with `ask` were said to its leads in a wake, up to
`upto` (`docs/tools.md`, "Following a session"): the next wake says those that still wait and came
after, whatever ended the turns between. No sign of activity.

| Field | |
|---|---|
| `agent` | |
| `upto` | The `seq` of the last `agent.asked` event the wake said: the questions past the wake's character budget, shown only as `[N more]`, count as said too, as requests do. |

#### `agent.reports_said`

The session's reports (`agent.reported`) were said to its leads in a wake, up to `upto`
(`docs/tools.md`, "Following a session"): the next wake says only those that came after, so that
each is said once, by the end of its turn, before it when the turn goes on, or by a later wake. No sign of activity.

| Field | |
|---|---|
| `agent` | |
| `upto` | The `seq` of the last `agent.reported` event the wake said. |

#### `agent.went_quiet`

A session a bot leads ended a turn with neither a report nor a question, no request of its held
and nothing queued for it, its count of idle turns at zero (`docs/bots.md`, "The sessions it launches"): the user's
messages to it after this event are said to the bot if it goes idle again after its reminder. No
sign of activity.

| Field | |
|---|---|
| `agent` | |

#### `agent.handoff_asked`

The bot that leads a session, or any bot whose task it serves, stopped it before the work of the
task was done (`docs/bots.md`, "A stopped task's handoff", #2077): the session is asked for its
handoff in one more turn. Recorded on the session's own machine, which keeps where its handoff
stands. No sign of activity.

| Field | |
|---|---|
| `agent` | The session. |
| `pilot` | The bot that stopped it, by its id there: a bot of that machine, or its stand-in. |
| `bot` | The bot's name. |
| `tasks` | The tasks the handoff is for: `{"id", "title"}`, ids of the bot's machine. |
| `at` | When it was asked. |

#### `agent.handoff_ended`

The session wrote its handoff (`report`, or its last message), or leaves none. No sign of
activity.

| Field | |
|---|---|
| `agent` | The session. |
| `state` | `written` or `none`. |
| `why` | Why there is none; `null` when written. |
| `waits` | `true` when its words wait for its place to answer (`docs/tools.md`, "Words said from a place that does not answer"): another event follows once they came or are lost. |

#### `agent.released`

Its process was let go; the next message starts it again.

| Field | |
|---|---|
| `agent` | |
| `reason` | `idle` (no turn for the idle release time), `restart` (the daemon that ran it is gone), `reload` (the user reloaded its tools, `agent.reload_tools`), `failed` (its turn failed for a reason that leaves its session usable: its `state_reason` says it until the next prompt, `docs/agents.md`, "A failed turn"), `died` (its process died: the next one loads its session, `docs/agents.md`, "A death") or `stopped` (an ended or failed root whose session is kept: it can be resumed now, `agent.resume`). |

#### `agent.died`

Its process ended by itself, while it opened its session too. It goes on in its own session
(`agent.released`, reason `died`), or the agent fails when it started again too often
(`docs/agents.md`, "A death").

| Field | |
|---|---|
| `agent` | |
| `code` | Its exit code, `null` when a signal ended it. |
| `signal` | The signal, `null` otherwise. |
| `during_turn` | Whether a turn was running. |

#### `agent.failed`

The agent cannot go on: its process could not start, its session could not open, an option it was
asked is not one it offers, it was replaced too often, its new workspace could not be prepared, or
its parent failed. Its process is stopped, and so is its tree; what was queued for it is
superseded. A root's failure is for the user to look at: `flottille inbox` lists it.

| Field | |
|---|---|
| `agent` | |
| `reason` | A sentence, masked. |

#### `agent.ended`

The agent was stopped (by the user, its parent, or its parent's end), or it was a child that
reported, or it was a root left alone for the days the user set (`inactive for 7 days`,
`docs/design.md` §5.7). Its process and its runs are stopped; what was queued for it is
superseded.

| Field | |
|---|---|
| `agent` | |
| `reason` | A sentence: `stopped by the user`, `its parent stopped`, `it reported`, `inactive for N days`… |

#### `agent.gate_mode_changed`

The user put the agent's session in Ask, Auto or Full (`agent.mode`, `docs/protocol.md`).

| Field | |
|---|---|
| `agent` | |
| `mode` | `ask`, `auto` or `full`. |

#### `agent.pinned`

The user pinned the session or unpinned it (`agent.pin`, `docs/protocol.md`): a pinned session is
never ended for inactivity (`docs/design.md` §5.7). The window's row and Agents panel follow it.

| Field | |
|---|---|
| `agent` | The session's root. |
| `pinned` | `true` once pinned, `false` once unpinned. |

#### `agent.options_pending`

The user (or a parent, for its child) changed the agent's model or effort (`agent.options`,
`docs/protocol.md`); the change waits to be set on its session between turns.

| Field | |
|---|---|
| `agent` | |
| `model`, `effort` | What is waiting, each `null` when it is not changed. |

#### `agent.options_taken`

The agent's session set the change, or what it took instead: from now it runs on `model` and
`effort` (what it reports it has, a provider's `default` named by the model it stands for), and
the agent's stored options follow (`docs/agents.md`, "The options").

| Field | |
|---|---|
| `agent` | |
| `model`, `effort` | What it runs on now. |

#### `agent.options_refused`

The agent's session refused the model or the effort of a change: it goes on with its previous
options, the value refused leaves the change, and the agent is not failed. An error that is not a
refusal is none: the change stays pending.

| Field | |
|---|---|
| `agent` | |
| `reason` | A sentence naming what the agent offers. |

#### `agent.options_replaced`

At a session's start, the model or the effort it was stored on is not one the agent offers (#1076):
it runs on the newest offered model of the same family, else on the provider's default, and its
effort is let go (it leaves the agent's `chosen`). The session is not failed and its message is sent; the agent's `chosen` and
`taken` follow (`agent.options_taken`), so that it is said once. Its conversation shows the
sentence (`docs/agents.md`, "The options").

| Field | |
|---|---|
| `agent` | |
| `reason` | `the model fable is no longer offered by the agent: running claude-fable-5-2`, or `the agent does not offer the model fable: running opus, its default`. |

#### `agent.resumed`

The user resumed an ended root (`agent.resume`, `docs/protocol.md`): it is idle again, on its own
session, which its next process resumes or loads. Its children stay ended.

| Field | |
|---|---|
| `agent` | |

#### `agent.reported`

The agent called `report` (`docs/tools.md`). A root's report is for the user: `flottille inbox`
lists it (`docs/cli.md`), and a pilot sees it with `events_since`.

| Field | |
|---|---|
| `agent` | |
| `text` | Its report, masked. |
| `unread` | Only when its place did not answer as it reported, so that its words could not be masked: a mark. `text` says why they wait (`docs/tools.md`, "Words said from a place that does not answer"). |
| `words_of` | Only in the event that says the words of an earlier one, or that they no longer come: the mark of that one. It is the agent's last report only when it made none since that one. |
| `waits_for` | Only when a session a bot leads gave it: the bot's own act its finished work waits for (`merge #12`), masked. |

#### `agent.done`

A session the user launched ended its turn with nothing of it left going, and did not say so itself:
no report nor question in that turn, no message queued for it, no request that waits, no command of
its that ends, no agent of its at work, no wake it set, no usage limit it waits for. What it follows
(a pull request) does not count. Said once for each such end, and not at all while its page is in
front of the user (`docs/design.md` §11). Never for a bot, a session a bot or another session leads
(its leader is woken), nor a routine's run. It is a row of the notification centre (`report`), no
sign of activity, and no event of its conversation: `agent.show` does not give it, and the last event
of a session at rest is still the end of its turn.

| Field | |
|---|---|
| `agent` | |
| `text` | The last message of the session, masked, its first 2,000 characters. |

#### `agent.told`

A bot told the user something with `tell` (`docs/bots.md`, "What the user sees"): its message in
its conversation, the only one its page shows by default, and a row of the notification centre
(`told`, which does as a report until the user chooses for it). Its other events are its work.

| Field | |
|---|---|
| `agent` | The bot's id. |
| `text` | What it told, masked: Markdown. |
| `fallback` | `true` when the bot left a message of the user's unanswered after its reminder: its turn's last message, told for it. Absent otherwise. |

#### `agent.asked`

The agent asked a question with `ask` (or `ask_user`, `ask_parent`, its old names): a child of its
parent, a led session of its pilot, any other root of the user. A question to the user:
`flottille inbox` lists it, and a pilot sees it with `events_since`. A question to a led
session's pilot is shown in the session, and its pilot is woken at the turn's end. When the pilot
no longer reads the session (it stops following it, it ends, or the user detaches the session),
each question still open to it is written again, to the user, with `moved_from`: the pilot's are
closed by it.

| Field | |
|---|---|
| `agent` | |
| `question` | The ask as one text, masked: a single question without options is its own text; several are numbered, each option listed under its question (what a parent or a pilot reads). |
| `questions` | Each question, masked: `{"question", "options"?: [{"label", "description"?}], "multiple"?}`. An event written before an ask could hold several has none: read it as the single question `question`, without options. |
| `to` | `user`, `parent` or `pilot`. |
| `pilot` | With `to` `pilot`: the pilot's id; `null` otherwise. |
| `moved_from` | Present on a question to the pilot moved to the user: the pilot's id. |
| `unread`, `words_of` | As in `agent.reported`: a question whose words wait for its place to answer, and the one asked again with them, which closes the first (`agent.answered`, `why` `shown`). |
| `routine` | Present on a question of a run a bot leads, and on one a bot asks the user for such a run (`ask`'s `run`): the routine, `{"id", "name"}`, which a client says over the question. |
| `offline` | Present on a question that went to the user because the machine of the agent of another machine that started the session (its parent or its pilot) was not linked: that machine's name (`docs/remote.md`, "Where a question goes when the parent is off"). |

#### `agent.pilot_told`

A led session an agent of another machine leads told that pilot, once its machine linked again,
what it asked the user while that machine was off and what the user answered
(`session-meanwhile`, `docs/remote.md`, "Where a question goes when the parent is off"): the
questions up to `upto` are not told again.

| Field | |
|---|---|
| `agent` | The session. |
| `pilot` | The pilot's id, on its machine. |
| `upto` | The number of the last `agent.asked` event told. |

#### `agent.titled`

A session was named (`docs/tools.md`, "The session's title"): by its agent (`session_title`), or by
the user (`agent.rename`), whose title then stays; a `session_title` its agent calls in a later
turn the user started answers them and is `by` `user`. The window's sidebar, header, quick switcher and
notifications follow it.

| Field | |
|---|---|
| `agent` | The session's root. |
| `title` | Masked. |
| `by` | `agent` or `user`. |

#### `agent.blocked`

Whether the session is blocked by someone else changed (`docs/design.md` §10, "Blocked by
others"): it came to rest with a subscription that waits on a person, or what it waited for came,
or it took a turn; or the checks it waits for at rest changed, one more ended. Derived from the
items the daemon keeps, never asked of the forge.

| Field | |
|---|---|
| `agent` | |
| `blocked` | What its line of the tree says now (`agent.tree`, `blocked`): `{"by", "why", "since"}`, or `null`. |
| `checks` | The same of `checks`: `{"pull", "ended", "of"}`, or `null`. |

#### `agent.updated`

What the session is about changed (`docs/design.md` §10, "What a session is about"): it took
another ticket in hand, opened a pull request, or what it held was closed or merged; also when
only the title of its ticket or pull request changed, or the checks of its pull request. Told once
per change, against what was last said; a session's first subject is one too. A burst of
events of the items is one change: each session it concerns is told at most once for it. An
ended session is told no more: it keeps the subject it had when it ended. It is told too, with
`run` instead of `subject`, when a run its tree followed ended (`docs/forges.md`, "Following a
run"): its root is the agent.

| Field | |
|---|---|
| `agent` | |
| `subject` | As `agent.list` gives it (`docs/protocol.md`): `null` when it holds nothing and never did, and when the ticket linked to its workspace, all it had, is unlinked. |
| `run` | Instead of `subject`: the run that ended, as `agent.list` gives it (`run`). |

#### `agent.detached`

The user detached a session from the agent that started it (`agent.detach`): `launched_by` is
`null` from then on and `detached_from` keeps that agent. There is no undo.

| Field | |
|---|---|
| `agent` | The session. |
| `from` | The agent it was detached from. |

#### `agent.stood_in`

An agent of another machine called a session of this one for the first time: it is kept here as
`<its id>@<its machine's key>`, shown nowhere but on the requests and in the leaves it makes. Its
`data` is empty. It is stored, and not sent to the subscribers as it comes.

#### `agent.claimed`

The user wrote to a routine's run (`agent.send`): the session is theirs from now on, a row of their
sessions as any they started, and `routine` is `null` on it (`docs/design.md`, "Routines"). Said
once, with that message.

| Field | |
|---|---|
| `agent` | The session. |
| `project` | Its project. |

#### `agent.answered`

A question of the agent may no longer wait: it took a message of the user (a root) or of its
parent (a child) while a question of its waited, or its session was replaced (but for a bot's
compaction) or resumed while one did, or the user answered an ask from its card (`agent.answer`). It tells a client to read the
root's open questions again (`agent.tree`, `questions`); it does not say which are open, the store
does: an ask is answered once the root took the answer of its card, a message of the user written
with that card in front of them, a bot's that says it answers it, or once the agent said a message
of the user's did (`docs/tools.md`, "Answering an ask"), and none asked before a replacement or a resume waits, but
across a bot's compaction (`questions_kept`).

| Field | |
|---|---|
| `agent` | |
| `why` | `replaced` or `resumed`, when that is why; `taken`, the answer of the card of `asked`, told before, reached the agent; `passed on`, whoever leads the session answered it; `shown`, `asked` only said that its words waited, and was asked again with them; `lost`, those words never came; absent otherwise. |
| `asked` | The number of the one `agent.asked` event it answers: with `agent.answer`, and when the agent took an answer while other asks still wait (one event for each answered). Without it, none waits any more. |
| `message` | With `asked`: the delivery of the user's message that answered it. |
| `by` | `agent` when the agent said that `message` answered `asked` (`ask`, `answered`); absent otherwise. |
| `answered` | Without `asked`, when the agent took what answered its last asks: each one, as an event with `asked` says it. |
| `answers` | With `agent.answer`: one per question, in order, `{"choices"?, "text"?}`, the words masked. The window shows them as a message of the user, until `delivery.withdrawn` names the answer (`answer-<asked>-…`). |

#### `agent.stuck`

The sweep found the agent stuck in a turn (`docs/agents.md`, "The sweep"): its session is
replaced.

| Field | |
|---|---|
| `agent` | |
| `quiet_ms` | How long nothing showed. |

#### `agent.replaced`

A new session takes the agent's work on (`docs/agents.md`, "Replacement").

| Field | |
|---|---|
| `agent` | |
| `epoch` | The new session's number, counted from 0 for the first. |
| `reason` | Why, a sentence. |
| `counted` | Whether it counts against the limit of replacements. |
| `questions_kept` | `true` for a bot's compaction (`docs/bots.md`, "Its compaction") and a change of account: its open questions stay open, and its new session waits on them. Absent otherwise. |
| `account` | The account it runs on from now on, when that is what changed (`docs/agents.md`, "A change of account"); empty for a provider that has one. Absent otherwise. |
| `provider` | The provider it runs on from now on, when that changed too. Absent otherwise. |

#### `delivery.queued`

A delivery was stored for the agent (`docs/agents.md`, "Deliveries"). One already stored under
the same id is not stored again, and has no event.

| Field | |
|---|---|
| `agent` | |
| `delivery` | Its id. |
| `kind` | `user`, `brief`, `launched`, `parent`, `child-report`… |
| `urgency` | `between-turns`, `urgent` or `redirect`. |

#### `delivery.sent`, `delivery.given_back`, `delivery.superseded`, `delivery.withdrawn`

Deliveries were sent (`how`: `prompt`, or `note` on a tool result), given back to the queue
(their turn failed), superseded (their agent ended first), or withdrawn (the user took back a
message they wrote to the root, before the root read it: `agent.unqueue`).

| Field | |
|---|---|
| `agent` | |
| `deliveries` | Their ids. |
| `how` | For `delivery.sent` only. |

### The events of a run

A command an agent ran with `run` (`docs/tools.md`), or a task the user ran (`task.run`). Every
event of a run has `agent`, the agent that started it (`null` for the user), `project`, and `run`,
its id.

#### `run.started`

| Field | |
|---|---|
| `agent`, `run` | |
| `name` | The task, `null` for a line of the agent's. |
| `line` | The line run, masked of secrets like a call's arguments. |
| `by_user` | `true` for a command of the conversation the user ran (`run.start`): the `agent`'s run, started by the user. |
| `folder` | Where it runs. |
| `ready` | `starting` for a task that says when it is ready, else `null`. |
| `url`, `url_error` | Its address, or why it has none (`docs/projects.md`, "Tasks"). |

#### `run.step`

The next command of a block the user runs (`run.start`) starts, or fails to, the one before it having
ended well.

| Field | |
|---|---|
| `agent`, `project`, `run` | |
| `begun` | How many of its commands were started, this one included. |

#### `run.ready`

A run of a task that says when it is ready is: its probe passed. Once as it starts, and again
each time it is ready after it was down; never after it ended.

| Field | |
|---|---|
| `agent`, `run` | |
| `url` | Its address, `null` without one. |
| `again` | `true` when it was down. |

#### `run.down`

A ready run is down, its process still running: a line held its task's `down` text, or two of
its probes in a row failed, an address answering 500 and above included (`docs/projects.md`,
"Tasks"). Never after it ended.

| Field | |
|---|---|
| `agent`, `run` | |
| `url` | Its address, `null` without one. |
| `why` | What said it: the line, or the probe's failure, masked. |

#### `run.ended`

| Field | |
|---|---|
| `agent`, `run` | |
| `state` | `exited` (by itself), `stopped` (`run_status` with `action: stop`, `run.stop`, the user's Stop on the turn that waited on it, its session ending, or its workspace removed), `interrupted` (the daemon stopped, or the one that ran it is gone). A call given up never stops its run. |
| `exit_code` | Its exit code, `null` when it did not exit by itself or a signal ended it. |
| `signal` | The signal that ended it, `null` otherwise: one from outside Flottille, whose own stops are `stopped`. |
| `stopped_by` | Who stopped it: `agent` (the agent that started it), `user` (also the user's Stop on the turn that waited on it), `restart` (a task that succeeded restarted it, `then.restart`), `session` (its session ended), `workspace` (an agent of its tree removed its workspace) or `daemon` (the daemon stopped); `null` for any other end. |

A restart (`run.restart`) is a `run.ended` with state `stopped` for the first run, if it ran, then a
`run.started` for the new one, of the same `agent`, `project` and `name`.

#### `run.needs`

A service the run's task needs (`docs/projects.md`, "Services") stopped while it runs, or runs
again: the agent that started it is told of a stop once (`service-stopped`, `docs/tools.md`), and
of its return once (`service-back`).

| Field | |
|---|---|
| `agent`, `project`, `run` | |
| `needs_stopped` | The services it needs that do not run now, in the order they stopped. |

#### `run.agent_folders_unchecked`

An agent's run ended and the daemon could not check all the agent folders of its place after it
(`docs/design.md` §7.1). `flottille inbox` lists it as an entry of kind `unchecked`
(`docs/protocol.md`, `inbox.list`), for a child's run too.

| Field | |
|---|---|
| `agent`, `project`, `run` | |
| `folder` | Where it ran. |
| `too_large` | The place is too large: the agent folders right in it and in its repositories were checked, one further down past 500,000 entries was not. Absent from an event of before it, which was one. |
| `interrupted` | The daemon stopped or crashed while the place was guarded: found at its next start, nothing there was checked nor put back. `agent` and `project` are the run's, `null` when it is not known. |
| `missing` | The daemon could not note all the agent folders before the run: nothing it changed there is known, nor put back. A run whose own snapshot failed is refused instead; this is said of runs already going on inside a place whose snapshot failed. |
| `unreached` | The folders of the place's repositories that are outside it (reached through a link), whose agent folders were not checked. |

#### `run.agent_folders_put_back`

The put-back of a run's place (`docs/design.md` §7.1) put back, or could not put back, what was
written in its agent folders. The run named is the last of the place's runs to end, which may not
be the one that wrote, nor one that started: the result of that run says it too, when it ran.
`flottille inbox` lists it as an entry of kind `put_back`, for a child's run too.

| Field | |
|---|---|
| `agent`, `project`, `run` | |
| `folder` | Where it ran. |
| `put_back` | The entries put back as they were, relative to the place. |
| `left` | The entries it could not put back. |
| `kept` | Where what it removed or replaced is kept, `null` when nothing was. |

#### `run.dismissed`

The user dismissed a command that ended (`run.dismiss`): it is no longer listed.

| Field | |
|---|---|
| `agent`, `run` | |

### The events of a leave

The user's leave for a session to write to another it did not start (`docs/tools.md`, "Sessions
that talk to each other"). Each has `writer` and `session`, the two agents' ids, `request`, the
number of the request it was given in, and `granted_at`. A leave also goes, with no event of its
own, when either session ends: `agent.ended` (or `agent.failed`) says it.

#### `leave.granted`

The user allowed the first message of `writer` to `session`: the writer's next messages to it
are judged as a write is, never asked again for the pair.

#### `leave.withdrawn`

The user took it back (`leave.withdraw`): the writer's next message to that session asks again.

### The events of an exception

An exception a session holds (`docs/design.md` §7.3): a rule of the gate the user lifted for that
session alone. Each has `agent`, the session's id, `rule` (`force-push`, `merge-blocked`,
`forge-state`), `why`, the agent's reason, masked, `request`, the number of the request it was
given in, `granted_at`, and `scope`, what it covers (`exception.list`). They are in the
session's history. An exception also goes, with no
event of its own, when the session ends: `agent.ended` (or `agent.failed`) says it.

#### `exception.granted`

The user allowed a call asked with `exception`: the rule no longer stops that session, and its
next calls are classed without it. One the session held for that rule is replaced, with no
`exception.withdrawn`: this event's `scope` is what it covers now.

#### `exception.withdrawn`

The user took it back (`exception.withdraw`): the rule stops the session again.

### The events of a service

The services of the machine (`docs/projects.md`, "Services"). Their runs also emit the events of a
run, with an empty `project`.

#### `service.started`

`{"service", "run", "line", "folder", "ready"}`: the daemon started it, for the user, an agent or
a task that needs it. `ready` is `"starting"` for a service that says when it is ready, else
`null`.

#### `service.ready`

`{"service", "run", "url"}`: it is ready.

#### `service.ended`

`{"service", "run", "state", "why"}`: its run ended; `state` is `stopped` (the user, an agent the
user allowed, or the daemon stopping) or `failed`, `why` the line that says why.

#### `service.changed`

`{"service", "change"}`: `added`, `edited` or `removed` in `services.toml` through Flottille, or
`outside`: it answered before it was started, and Flottille started nothing.

#### `service.needed`

`{"run", "project", "name", "services", "running"}`: a run of the task `name`, which needs the
`services` (those they need included), started (`running` true) or ended: what runs and needs
them changed.

### The events of a subscription

A subscription (`docs/design.md` §5.6) opens and ends; each event has `agent`, the agent it wakes,
and `subscription`, its id. What it delivers is a `delivery.queued` of kind `subscription`.

#### `subscription.opened`

An agent subscribed (`forge` `subscribe`), asked to be woken (`wake`), or started a run it
follows (`forge` `run`). Subscribing again to the
same target replaces the agent's subscription: the old one
ends first, `cancelled`. A wake moved opens again, the former one ending `cancelled`; one whose instant
changed with the machine's time zone is said opened again under its own id.

| Field | |
|---|---|
| `agent`, `subscription` | |
| `source` | What produces its events: `forge`, `tickets`, `timer` for a wake, `session` for the following of a session the agent started for the user, or `run` for the following of a run it started (`docs/forges.md`, "Following a run"). |
| `named` | What it watches in a few words, as the agent reads it (`pull request #12 of api, workspace login`; `wake: <why>`; `run #43 of api (custom: nightly on app/login)`). |
| `events` | The events it waits for. |

#### `session.following_paused`, `session.following_resumed`

The two sessions of a following (`docs/tools.md`, "Sessions that talk to each other") wrote to each
other fifty times with no message of the user's in either: the following pauses, and wakes nobody
until it resumes, and the `session_send` between the two are refused. A message of the user's to
either session, or the window's Resume (`subscription.resume`), resumes it.

| Field | |
|---|---|
| `agent` | The session that is followed, a root: the user's. |
| `follower` | The agent that started it and follows it. |
| `exchanges` | (`paused` only) How many were written: 50. |

`flottille inbox` lists a pause as an entry of kind `paused` (`docs/protocol.md`, `inbox.list`).

#### `subscription.ended`

A subscription is over, once.

| Field | |
|---|---|
| `agent`, `subscription` | |
| `why` | `delivered` (the end of its target, with what it waited for of that read, or a wake's time, or the end of a followed run, was delivered; an event that leaves the target open is delivered and ends nothing), `expired` (the deadline the agent gave passed, said to the agent), `cancelled` (the agent's `unsubscribe`, the user's `subscription.cancel`, or a new subscription to the same target), `agent-ended` (its agent ended), `session-ended` (the session it followed ended or failed, said to the agent), `handed` (it goes on for another agent: a session its bot stopped hands it to the bot, or to the bot's stand-in on the session's machine, which hands it to the next session of the task, #2077), `unavailable` (until #257, when a subscription held a watch of its own: the daemon could not watch its target again after a restart). Only the first two wake the agent. |


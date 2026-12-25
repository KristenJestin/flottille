# The developer mode

The developer mode is a log of what Flottille decides and why, for the person and the agents
working on Flottille: after the fact, it says what the gate decided on a call and for what
reasons, what the Auto judge was given and what it answered, the request it made and what came of
it. It is off by default; off, nothing is written beyond what Flottille always writes, and nothing
is put together to be dropped.

It is switched in Settings ("Developer mode"), with `flottille developer on` and `off`
(`docs/cli.md`), or by the daemon's `developer.set` (`docs/protocol.md`). The choice is
`log = true` in `developer.toml` of Flottille's configuration folder
(`$XDG_CONFIG_HOME/flottille/developer.toml`), absent while it is off; the daemon reads the file at
start and again on each `developer.show`.

## Where the log is

`$XDG_STATE_HOME/flottille/developer.log` (or `~/.local/state/flottille/developer.log`), readable by
the user only. Past 10 MB it is moved to `developer.log.1`, replacing the one there, and a new log
begins: the two hold the last 10 to 20 MB. Settings and `flottille developer show` say its path. In Settings, **Open folder** beside the path
opens that folder (Flottille's state folder: the log, its rotated copy, `daemon.log`, `findings.json`)
with the system's default handler, and so does the **Open folder** of the toast that says where
**Export findings** wrote its file. The folder is a path of the computer the window runs on, so
the button is on this machine's own Developer mode only: another machine's page keeps its path
as text.

## The findings

The agents Flottille runs hit Flottille's own bugs (a tool that answers wrong, a refusal that makes
no sense, a step that hangs), and meet what works but costs them (five calls where one would do, an
answer they must read twice, an argument a tool lacks, a tool they look for and do not find).
Without a place to say it, they say it in a conversation where it is lost, or work around it and
nothing is kept. While the developer mode is on, the `services` tool offers two more actions (a tool that
offers actions already, every agent has it, and the gate lets these through in every mode; the
choice is written in `docs/tools.md`, "Findings"): `report` files a finding about Flottille itself,
`find_reports` searches the open ones. Off, the tool does not list them and a call of either is
refused.

- **Three kinds.** `bug` (the default): Flottille did something wrong. `friction`: it worked, but
  at a cost the agent can say. `idea`: something missing that would have helped. For a friction and
  an idea, what was expected is what the agent wished for, what happened is what it had to do
  instead (the workaround, the calls it took), what it called stays what it called, and it names
  the task it was doing, in one sentence, so that it is judged against a real need. An idea or a
  friction comes from what the agent just did, never a wish list; one per need; never about the
  project's code or the user's request.
- **One finding per need, with its occurrences.** A finding is its kind, a title, what was expected,
  and its occurrences: when, which session (the agent's id), what it called, what happened this
  time, what differs from the others, and the task it was doing. The first report makes the finding
  and its first occurrence; a later report that names the finding adds an occurrence (with its own
  task for a friction or an idea; the kind stays the finding's). The finding shows its count, which
  is how many times it was met, and its first and last time. Flottille matches nothing by itself:
  the agent searches (`find_reports`, every word of its query in a title or any text of an open
  finding) and judges whether its own is there.
- **Kept in the store** (`findings`, `finding_occurrences`), not in the log: the log is rotated, the
  findings are the maintainer's until the lead agent files them. A finding kept before the kinds is
  a bug. At most 500 findings and 200
  occurrences for one, so that an agent that loops does not fill it.
- **Masked before they are stored**, with the path a tool's output takes (`mcp::masked`): the
  daemon's secrets and those of the agent's place become `[masked]`, so neither the store nor the
  export ever holds one.
- **Exported, not filed by Flottille.** `flottille developer reports` lists them (`--json` prints
  every finding, `--export` writes the open ones to `findings.json` in the state folder and says
  where: a filed finding is the lead agent's no more), by kind (bugs first, then frictions, then
  ideas; the open ones of a kind first), the Developer section of Settings lists them, each with
  its kind as a chip, says how many are open, and has the same export button. `flottille developer
  reports filed <id> <address>` marks a finding filed with its issue's address, and so does
  **Mark filed…** in the finding's "⋯" in Settings (the same `developer.report_filed`, on the
  machine whose findings these are): a filed finding is no longer searched, and a bug that comes
  back after its issue is a new finding.
- **What became of the issue.** A filed finding's row says "Filed as #1540" and, once Flottille
  has read it, the state of the issue: `open`, `closed`, or `fixed in 0.4.5`. It is read through the
  user's own `gh` when the page opens (`developer.report_issues`), kept for 30 s, and never holds
  the page: a forge that cannot be reached, or an address that is not a GitHub issue's, leaves the
  address alone (only an address `https://github.com/<owner>/<name>/issues/<n>` is asked of `gh`).
  `fixed in` is said only when Flottille can tell for sure: the issue was closed by a pull request
  that was merged, and the merge commit is in a **stable** release of that repository, the first
  one that holds it, named only once every stable release before it is known not to; else it says
  `closed`, never a guess. Betas and other pre-releases (and drafts) are left out on purpose: a
  fix that only a beta holds says `closed` until a stable release ships it.

The export is one JSON document, `{"findings": [...]}` (the file holds the open findings, `--json` all of them), each finding `{id, kind, title, expected,
count, first_at, last_at, filed, occurrences: [{id, at, session, called, happened, differs,
task}]}` (`kind` `"bug"`, `"friction"` or `"idea"`, times in milliseconds since the Unix epoch,
`filed` the issue's address or `null`, `differs` and `task` a text or `null`). A reader ignores a field it does not know, and a field is never renamed. It holds nothing
else: no credential, no path but what the agent wrote.

## What it never holds

Every text of a line is masked before it is written, as everywhere in Flottille: the values of the
daemon's variables whose names say they are secrets, tokens of the kinds Flottille recognises,
private keys, and the secrets of the agent's place (its `.env` files) for a call. The agents' login
files are never read, so nothing of them can reach it. A call's arguments are those the store
records: each text cut at 500 characters, the brief of a launch in a new workspace left out. A line
is masked as it is written and never again: a secret the setup of that workspace writes later is not
known yet to the judge's input of its launch. The judge's input is its prompt, which holds the call
already masked and cut as `docs/design.md` §7.1 says.

## The lines

One JSON object per line. Every line has these fields; a reader ignores a field it does not know,
and a field is never renamed.

| Field | |
|---|---|
| `at` | When it was written, in milliseconds since the Unix epoch. |
| `kind` | `call`, `event`, `models` or `items`. |
| `agent` | The agent the line is about; `null` for an event about no agent. |

### `call`

One of an agent's tool calls, once Flottille answered it: what the gate decided, the judge, the
outcome.

| Field | |
|---|---|
| `tool` | The tool's name, without the `mcp__flottille__` prefix. |
| `call_key` | The call's key (`claudecode/toolUseId`), `null` when the call had none. |
| `arguments` | The arguments, each text cut at 500 characters. |
| `gate` | `allow`, `judged` (to judge, allowed by the judge), `full` (to judge or base, allowed by Full mode), `deny` or `ask`; `null` for a call refused before the gate (the agent has no such tool, or was replaced). |
| `allowed_by` | Who let a held call through without the user: `the judge` or `Full mode`; else `null`. |
| `class` | For a call the gate held: `judge` or `base`; else `null`. |
| `reasons` | Why the gate held it, one sentence each; empty when it did not. |
| `judge` | When the Auto judge was asked: `{"by", "provider", "model", "input", "answer", "verdict", "reason", "duration_ms"}`; else `null`. `input` is the whole prompt it was given (`null` when it could not be asked, for a line or a path too long), `answer` what it said, whole (`null` when it said nothing in time or failed), `verdict` `allow`, `ask` or `failed`, `model` `null` for the provider's default. |
| `outcome` | `ok`, `refused`, `failed` or `held`. |
| `request` | For a held call: the number of the request it made, which the `approval.*` events carry; else `null`. |
| `error` | The text the agent was given for a refused or failed call; else `null`. |
| `result_chars` | The length of the text the agent was given, in characters, before it was cut. |
| `duration_ms` | How long the call took. |
| `reads` | For a `forge` or `tickets` call that ran command lines of `gh`, `bkt` or `acli`, or was answered from what an earlier call read: `{"ran", "total_ms", "slowest_ms", "cached"}`, the number of command lines, the sum of their durations, the slowest, and whether the 30 s cache answered; else `null`. Reads that ran together make `duration_ms` near `slowest_ms` and well under `total_ms` ([`forges.md`](forges.md), "How fast `forge show` is read"). |
| `run` | For `run`, the id of the run it started or joined (the `run` of its `run.*` events); else `null`. |

### `event`

An event of the daemon (`docs/events.md`) that reaches a decision or comes of one, as it was
emitted: the requests and their answers (`approval.*`), the deliveries (`delivery.*`, `how` said
by `delivery.sent`), an agent's process and session (`agent.created`, `agent.started`,
`agent.resumed`, `agent.released`, `agent.died`, `agent.failed`, `agent.ended`,
`agent.replaced`), its mode (`agent.gate_mode_changed`), its permissions
(`agent.permission_answered`), its provider's errors (`agent.provider_error`,
`agent.provider_limit`), the commands run (`run.started`, `run.ended`), a setup step that failed
(`workspace.step_failed`), the judge chosen (`provider.judge_changed`), and the daemon's start and
stop.

A command line an agent ran with `run` is in the log as its `call` line, which says the run's id
(`run`): its `run.started` is never written, and its `run.ended` only when the call's line does
not tell its end, that is when it outlived its call, or did not exit with code 0 (it failed, was
stopped, or was interrupted). A task run (by an agent or by the user), and a command restarted,
keep both events. The events reach the clients all the same.

| Field | |
|---|---|
| `seq` | The event's number. |
| `name` | The event's name. |
| `data` | Its fields, as `docs/events.md` gives them. |

### `models`

A provider's models were read with no prompt (`docs/agents.md`, "The models"), or could not be.
Written only while developer mode is on, as every line: a failed listing is said nowhere else.
`agent` is `null`.

| Field | |
|---|---|
| `provider` | The provider's name. |
| `outcome` | `read` or `failed`. |
| `models` | For `read`: how many models it offers. |
| `error` | For `failed`: why, masked (the program is missing or failed, it is not signed in, it was over time). |

### `items`

A round of a project's Jira tracker read one of its projects (`docs/items.md`): how many work
items its two searches found, so that a "Mine only" that lists nothing can be told from a search
that answered nothing. `agent` is `null`.

| Field | |
|---|---|
| `project` | The Flottille project. |
| `tracker` | The Jira project's key. |
| `listed` | How many work items the search of what changed found. |
| `mine` | How many of them the search with `currentUser()` found. |
| `assigned` | How many of them the search with `assignee = currentUser()` found. |
| `nulls` | How many work items the three searches answered as `null`, left out. |
| `cut` | Whether a search reached `bound`: the work items past it are not read. |
| `bound` | How many work items a search reads at most, page after page. |

## Timings

When Flottille is slow (seconds to open a session, low CPU and memory), the time is spent waiting:
on the daemon's lock, the store, another machine, a forge, or the window itself. **Record timings**
(Settings › General › Developer mode, beside "Log what Flottille decides") says where. While it is
on, the daemon appends one JSON line per measured step to `$XDG_STATE_HOME/flottille/timings.jsonl`
and the window to `timings-window.jsonl` beside it; past 5 MB each writer moves its own file to
`.1`. It is off by default (`timings = true` in `developer.toml` while on, `developer.set
{timings}`, which writes a file that cannot be read anew); turned off, the next line is not
written. Off, each place costs one atomic read; on, a request adds its parts up in atomics of its
own, and a thread of its own writes the lines, never under a lock of the daemon's. A request's
line is handed to that thread before its answer is sent and reaches the file shortly after, in the
order the lines were handed: a client that has its answer may not find the line yet.

The files are made to be sent back: **no line holds a text of the user's**, no message, path,
title, project, ticket, id, command line, argument or secret. Only method and event names, the kind
of client, counts, sizes and durations (milliseconds, to the tenth).

The daemon writes:

- `request`, per request answered: `method`; `client` (`window`, `cli`, `mcp`, read from the
  subcommand of the client's program, or `remote` for another machine's); `hop` (below);
  `lock_wait_ms` and `lock_held_ms` (the store's lock); `store_ms` and `store_accesses` (each read
  or write of the store, which may run several queries); `machine_ms` (waiting on another
  machine); `forge_ms` (`gh`, `bkt`, `acli`); `bytes` (the answer's); `total_ms`; `failed`. What a request
  does in a task it spawned, or on a thread of its own, is not added to its parts: it counts as
  "at work in the daemon".
- `event`, per event sent to a client: `name`, `bytes`.
- `sample`, every 10 s: `connections`, `subscriptions`, `agents` (with a process), `store_bytes`,
  `said` (what sessions said not written yet), `bus` (events not read yet by the slowest
  subscriber).

The window writes:

- `action`, per action that opens something: `id`, `action` (`session`, `page`, `panel` (the
  session's rail with its Agents, as a drawer, or a run's output), `settings`, `dialog`),
  `first_frame_ms`, `requests`. Its first frame with content is the frame drawn once a session's
  history is read, a page's skeleton gone, the panel or the dialog drawn, Settings drawn with what
  it read of the daemon.
- `round_trip`, per request: `action` (the id of the action opening then, or `null`), `method`,
  `ms`.
- `slow_frame`: `view` (`shell`, `main`, `conversation`, `settings`), `ms`: a view that took longer
  than 50 ms to build its frame (its elements, not their layout and paint).
- `frames`, every 30 s: what the window drew since the last one, whatever asked it: `over_ms`,
  `frames`, `asked` (how many times a view asked to be drawn), the time of one frame on the main
  thread (`draw_ms`, of which `layout_ms`, `prepaint_ms`, `paint_ms`) and to present it
  (`present_ms`), and `built`: the ten types of views built most often, `{view, count}`. A view is
  named by its type, never by what it shows; those that are drawn again from the last frame are
  not counted. `ticks` says who the frames of the window's clock were drawn for, `{who, count}`:
  `face`, `writing` (what an agent writes), `thought` (its running time), `run`, `pulse` (the dot
  of a wait), `spinner` (once a second). Several share a frame; one that is in none was asked by a motion or an event.
- `event_wait`: `name`, `ms`, from the event's storing to the window's link handling it.

Each window records on its own (several windows of one process each keep theirs) and follows this
machine's daemon, whichever machine it shows: while another machine is shown, its requests are
asked of this machine's daemon, which carries them, and they are written here.

**Machines are one.** A request carried to another machine is written here with all its time as
`machine_ms`, its `bytes` 0, and a `hop`: the start of the signed request's random nonce. The other
machine writes its own line, `client` `remote`, under the same `hop`, in its own file: what it did
with the time is read there, by running `flottille timings` on that machine.

**`flottille timings [--since 10m] [--json]`** (`developer.timings`) reads both files and says the
slowest actions and methods (count, p50, p95, max), the lock waits and the store time, how many
requests went to another machine and how long they spent there, what the window last drew (frames
a second, the time of one by part, what its clock drew for, the views built), and where the time goes: for the
slowest action, the method whose round trips weigh most in it and the part of that method's time
that weighs most ("72 % of the wait to open a session is `agent.tree` waiting for the lock"). The
same summary is under the switch, with **Copy summary** to paste it in a message, and the file's
path. It only measures: what it finds gets its own issue.

## Reading it

```
$ jq -c 'select(.kind == "call" and .judge != null) | {agent, request, verdict: .judge.verdict}' \
    ~/.local/state/flottille/developer.log
$ jq -r 'select(.request == 12) | .judge.input' ~/.local/state/flottille/developer.log
```

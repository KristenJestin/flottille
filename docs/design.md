# Flottille: design

Flottille runs coding agents for one person on their own machines. Each agent is a real process
that Flottille owns, works in a place Flottille prepared (a set of git worktrees), and uses only
the tools Flottille gives it. An agent can launch other agents: for the agent they are its
sub-agents, for Flottille they are ordinary agents tied to a parent, which Flottille keeps
informed and wakes when something happens to them.

This document is the reference for what Flottille is and how it is built. It stands alone: the
mechanisms it reuses from an earlier, larger project are written out in full in
[`reference/hemera.md`](reference/hemera.md), the real multi-repository case it must handle is in
[`reference/multi-repo-case.md`](reference/multi-repo-case.md), the way of handing work between
agents that it must build in is in [`reference/orchestration.md`](reference/orchestration.md),
what the MCP protocol and its main client do today, and the rules Flottille's two MCP doors follow
because of it, are in [`reference/mcp.md`](reference/mcp.md), how the daemon waits for and ends
its children is in [`reference/processes.md`](reference/processes.md), what the daemon says and
does when it stops answering is in [`reference/daemon.md`](reference/daemon.md), what is known
about the window toolkit is in [`reference/gpui.md`](reference/gpui.md), and how another program
shows a bot's face is in [`reference/face.md`](reference/face.md).

## 1. What Flottille is, and what it is not

**It is:**

- A **daemon** that owns projects, workspaces (worktrees), agent processes, their conversations
  and their tree, everything they asked for, and the services of the machine: the programs every
  project shares (a database, an API the apps call), each run once on demand (`projects.md`,
  "Services").
- A **command line** (`flottille …`) that drives all of it, with `--json` outputs and a `watch`
  event stream (one JSON object per line). Other programs (a desktop shell, a status bar, a
  script) integrate Flottille through these, never by reading its database.
- A **local MCP server** with two doors: the tools of the agents Flottille runs, and a *pilot*
  door through which an agent running outside Flottille (for example a coding agent in a
  terminal) drives it: list projects, start root agents and talk to them, read every agent's
  state and conversation.
- A **window** (GPUI) that is one more client of the daemon: projects, the places where their
  work happens, sessions with their tree of agents, a live conversation with the root agent, the
  approvals that reach the user.

**It is not (yet):** a planning tool. There is no specification workflow, no phases, no proof
system, no remote judge. Those may come later; the first milestones must give something to use and
try quickly. When in doubt, the smaller thing wins.

**It is generic.** Nothing is tied to one machine, one desktop, one forge or one agent. Links open
with the system's default handler, colours are Flottille's own unless the desktop provides a
theme to follow (§10), paths come from XDG.

**The user talks to root agents only.** A child belongs to its parent: the parent reads it,
writes to it and is written to by it. The user can read any agent of a tree, never write to a
child, and a child never asks the user anything: what it needs goes to its parent (§5.1, §7).

## 2. Vocabulary

| Word | Meaning |
|---|---|
| Project | A folder. Either a git repository itself, or a folder holding several independent repositories (and possibly being one itself). |
| Repository | One git repository of a project, with its path relative to the project folder, its base branch rule and its remote. |
| Workspace | The place one piece of work happens: one git worktree per repository it takes, on one branch name, in one folder, prepared by the project's setup. |
| Setup | The project's ordered preparation steps for a new workspace: copy, link, run, plus the workspace's variables. |
| Tasks | The project's named command lines (`api:dev`, `test`, `lint`…), runnable by the user and by agents. |
| Skill | A text of the project an agent reads with a tool when its task needs it: a path of the project folder, or a text Flottille keeps. |
| Command | A project's named instructions, sent to a session as `/name`. |
| Agent | One agent session: a provider (Claude Code first), a model, a role, a place, a conversation, a state. Survives process restarts; can be replaced. |
| Root | An agent the user started. The only kind of agent the user writes to and the only one that can need the user. |
| Lead | An agent that has children. Any agent can be one, within the limits. |
| Child | An agent launched by another agent through Flottille's tools. Tied to its parent for life and belongs to it: only its parent writes to it; the user can read it. |
| Place | Where an agent works: the project folder itself (`main`) or one of its workspaces. |
| Session | A root agent and every agent it launched, shown as one conversation; it works in one place. |
| Delivery | A message Flottille hands to an agent (a child's report, a child's question, an approval request or result, a user message to a root), stored before it is sent. |
| Report | What a child returns to its parent when it is done, through the `report` tool. |
| Approval request | A tool call the gate held. A root's request is the user's; a child's request is held by its parent, which denies it or forwards it up (§7). The agent is answered at once; the result comes later as a delivery. |

## 3. Architecture

```
            ┌───────────── window (GPUI) ─────────────┐
            │  projects · places · sessions · agents  │
            │  conversation · reply · approvals       │
            └───────────────────┬─────────────────────┘
                                │ socket protocol (JSON lines)
 shell / bar / scripts ── flottille CLI (--json, watch) ──┐
                                │                          │
 outside agent ── flottille mcp (stdio, pilot door) ───────┤
                                ▼                          │
 ┌──────────────────────────── daemon ──────────────────────────────┐
 │ store (SQLite) · projects · workspaces/git · gate · deliveries    │
 │ sessions tree · sweeps · command runs · event bus                 │
 │ MCP server (HTTP, 127.0.0.1, per-session bearer token) ◄──────┐   │
 │ ACP client ──► Claude bridge (ACP) ──► claude ────────────────┘   │
 └───────────────────────────────────────────────────────────────────┘
```

- **One daemon per user**, started on demand by the CLI or by a user service. It is the only
  process that spawns agents, runs git, or writes the store. Socket in `$XDG_RUNTIME_DIR`,
  state in `$XDG_STATE_HOME/flottille` (or `$XDG_DATA_HOME`), configuration in
  `$XDG_CONFIG_HOME/flottille`. The folder is checked to be owned by the user. It runs on Linux and
  macOS, with the same folders in the home where no variable is set; what macOS does not have yet
  (a push of an agent's, a connection's program, notifications, sounds) is refused or said, never
  skipped in silence, and its runs and git are confined by its own sandbox (`docs/vault.md`, "The
  sandbox of macOS").
- **The socket protocol is the API.** JSON request/response plus a subscription for events.
  It is written so that the same protocol can later travel over the network (see section 12):
  every request is self-contained, identifiers are opaque strings, nothing depends on sharing a
  file system with the client except paths the user typed.
- **Store**: SQLite (bundled), one file. Agents' conversations (the ACP events), tool calls,
  approvals, deliveries, sessions, projects, workspaces, steps, command runs, and every pull
  request and ticket of the projects (`items.md`). It keeps everything, and stays fast whatever
  its size because every read the window causes goes through an index, never through the whole
  log nor JSON read from it: the events by name (`events_by_name`), an agent's events by name
  (the name kept beside them in `agent_events`).
- **Events**: everything that changes emits an event on the bus; `flottille watch` prints them,
  the window renders them. The event names and fields are a documented contract (`docs/events.md`,
  written with the code). Every event has a sequence number and is stored: a client that drops
  its connection resumes from the last number it saw (`flottille watch --after <n>`), which is
  what a window reopening, a status bar restarting or, later, a phone on a flaky network need.
- **Building blocks**: Rust 2024, tokio, `rusqlite` (bundled), `serde`/`serde_json`, `clap`,
  `agent-client-protocol` (the official ACP crate) for the agent side, `rmcp` (the official MCP
  crate) for the MCP server, GPUI Fast with gpui-kit for the window (see `reference/gpui.md`).
  The user's own `git` binary, spawned without a shell, never a git library.

## 4. Agents

### 4.1 Running them over ACP

Flottille is an ACP client. Each agent session is one process speaking ACP on stdio:

- **Claude Code** (first): Flottille's own bridge, `flottille bridge claude`, written in Rust
  inside Flottille's binary. It speaks ACP to the daemon and drives the user's own `claude` in its
  stream-json mode, at the version of `claude` Flottille was checked against (`flottille doctor`
  warns on another). Nothing else is installed: the user's `claude`, signed in (or given
  `ANTHROPIC_API_KEY`), is the only prerequisite. How the bridge maps ACP to `claude` is
  in `docs/agents.md`.
- **OpenCode**: the user's own `opencode acp`, its configuration moved into Flottille's data
  folder and its bare agent given in its environment (`docs/agents.md`, "Bare mode for
  OpenCode").
- **Codex**: Flottille's own bridge, `flottille bridge codex`, in front of the user's
  `codex app-server`, which it starts with Codex's configuration moved into Flottille's data
  folder, every tool of its own switched off and no environment (`docs/agents.md`, "Bare mode for
  Codex"). Gemini CLI speaks ACP natively too.

Each is a provider, an entry of its own in the daemon; which are enabled is the user's
(`providers.toml`), and each agent runs on one (`docs/agents.md`, "Providers"), a session's until the user gives it another (§5.9). The
daemon reads the models of each enabled provider whose program is there, in the background and
without a prompt (Codex's `model/list` with no thread; Claude's and OpenCode's agent started as
for a session, with no user message): at the daemon's start, when the provider is enabled, and
when its program (path or modification time), the names of its API keys set or the presence of
its sign-in file change. The first session can be given a model (`docs/agents.md`, "The
models"). A model a session was stored on that the agent's list no longer holds (an alias its
update dropped) runs as the newest offered of its family, by the version in its id, else as the
provider's default; a model the user asks is never replaced, only refused. A model
or an effort the agent does not offer never ends a session nor drops its message: the session
starts on what replaces it and its conversation says why, once.

Handshake, session open order (resume, else load, else new), model/effort/mode options, event
mapping, cancel, idle release of processes and death handling follow `reference/hemera.md` §1.

Flottille runs the agent CLIs the user installed and signed in to; it provides no login of its
own and never reads or copies credentials.

The one credential Flottille holds is what the user puts in its **vault** (`vault.md`): secrets
kept by the operating system's keyring, never by a file of Flottille's nor its store, set by the
user only (the window, or `flottille vault set` reading the standard input, never an argument),
and **never returned** by any method, client or tool, nor written to an event or a log. Agents see
the entries' names and what they are for (`vault list`), never a secret: a tool of Flottille's that
needs one takes the entry's name and the daemon puts the secret where it goes itself. An entry tied
to a project is seen by that project's agents only. Every value of every entry is masked in
whatever the daemon stores and shows.

### 4.2 Bare mode: the agent has only Flottille's tools

Every agent runs in bare mode (`reference/hemera.md` §2): no built-in tools, no user or project
settings, no skills, no plugins, no user MCP servers, only Flottille's MCP server. For Claude,
set by the bridge on `claude` itself: `tools: []`, `settingSources: []`, `strictMcpConfig: true`, `allowedTools` = the exact names of
the session's Flottille tools, a custom system prompt, and the two MCP timeouts raised. For
OpenCode, set in its environment: every tool denied but Flottille's, its own agents disabled,
its prompt the agent's instructions, and no configuration of the user's or the project's. For
Codex, set by the bridge on `codex app-server`: its own folder, a list of switches that turn its
tools off, a model catalogue that gives no model any, no environment in any thread, the agent's instructions in place of Codex's, and
Flottille's server alone; Codex has no allowlist, so the installed one is checked by what it offers a
model, whatever its version (`docs/agents.md`, "The start check"), and the bridge also fails a turn in
which a tool of Codex's own starts.

Nor does it reach the web but through Flottille: no fetch or search tool of its provider's, only
`web`, which the daemon performs under the gate, never to this machine nor a private network,
and which judges a URL the agent built (`tools.md`, "The web").

This is what makes the rest hold: with no shell and no native sub-agent tool, an agent **cannot**
start another agent (no `Task`, no `claude --bg`, no background shell) except through
`agent_launch`, and it cannot do anything the gate did not see (in Full, what a command it runs
does is the user's own, §7.1). Nor can it drive the daemon from
a command it runs: the daemon refuses a client that descends from it (`docs/protocol.md`,
"Transport"), but in Full, where nothing confines a command, one it runs can start a process
that does not descend from it (`systemd-run --user`), which the daemon then accepts, or drive Flottille's window through the
desktop's accessibility bus: it can then answer a card there (Allow, Deny, a vault entry, the
mode), its own session's or another's, and the daemon takes and records the answer as the user's.
Its instructions say never to; nothing enforces it in Full. The agent's own permission
prompts answer themselves: Flottille's tools are allowed, anything else is rejected.

### 4.3 The tools an agent gets (first milestones)

Generic tools, as specified in `reference/hemera.md` §3 (arguments, limits, exact refusal texts),
with the result sizes, descriptions and annotations of `reference/mcp.md` §4:

- files: `fs_read`, `fs_list`, `search`, `fs_write`, `fs_edit` (read-before-write fingerprints,
  temp file + rename, all-or-nothing edits);
- tasks and runs: `tasks` (the project's tasks, written by a root only), `run` (a task or one
  line, **never a shell**), `run_status` (a run's output, or its stop; the list of the agent's runs with no run);
- the services of the machine (every agent): `services`, which lists them with their state and
  starts one, judged as a run of its line in its folder; its stop is always held for the user,
  in every mode, and a root's writes are judged as a task's (`tools.md`, "Services");
- the user's vault (every agent of a project that sees an entry): `vault`, which lists the
  entries' names and what they are for, never a secret (`vault.md`);
- forges (every agent of a project whose repositories declare a forge, in `main` as in a
  workspace): `forge`, which lists and reads the pull requests of the place's repositories and
  their checks (`forges.md`), and opens, comments, edits or merges them or re-runs a failed
  pipeline, each write a call to judge (§7); in `main` it names the workspace;
- the workspace (every agent): `workspace`, which lists and reads the workspaces, and, for a root,
  creates and prepares them, and removes one, which follows the session's mode as any write, and
  is held for the user's discard whatever the mode when work would be lost: the one it works in
  too, once its work is done, which stops its commands there and moves the session to `main`;
- skills: `skill_read`, one of the project's skills, texts read when relevant (`skills.md`);
- the web (every agent): `web`, which reads a page (its main content as Markdown, a PDF's text)
  or searches through DuckDuckGo, never this machine nor a private network; a URL the agent was
  shown passes, one it built is judged, since a GET sends out what the URL holds; it also calls
  an API, signed in with a vault entry the agent names and never sees, each write a call to
  judge (`tools.md`, "The web");
- tickets (every agent of a project that declares a tracker, in `main` as in a workspace):
  `tickets`, which lists, searches, reads and writes the tracker's tickets, GitHub issues or Jira
  work items, each write a call to judge (`tickets.md`);
- the project (a root): `skills` and `commands` (list, show, add, edit, remove), `setup` (its
  steps, numbered) and `project` (its settings, its forges and tracker, its rules), and the writes
  of `tasks`, what the window does, each change a call to judge, a change of the tracker or of the
  rules base, a line it sets judged as a run of it (`tools.md`, "The project", `projects.md`);
- the user's connections (every agent of every project but those a connection excepts, while
  Connections is on and the connection reviewed): `conn_<name> {action, arguments?, for?}`, one
  tool per MCP server the user declared, the daemon being its client; its description written by
  Flottille, `help` answered from what the user accepted, each call judged unless the user marked
  its action (`tools.md`, "Connections", `extensions.md`, "Connections");

Flottille's own tools:

- `agent_launch {kind, title, brief, model?, role?, workspace? | new_workspace? + base + repositories?}`:
  `kind` is required and never guessed. `helper` starts a helper in the caller's own place, never
  another (a workspace named is refused, naming `session`), refused (never queued) above the caps.
  `session`, for a root only, starts a child session in a workspace (existing or new, which says
  in `base` where it starts, never assumed: `tools.md`, "Where a session starts") or its own
  place, judged, in the tree's mode, its first message the agent's and never the user's, base when
  that root was itself started by an agent (`tools.md`, "Sessions an agent starts"): it asks
  the caller its questions and wakes it at each end of its turns, until the user keeps it for themselves. It answers at once
  with the id. With `project`, a session is started in another registered project, held for
  the user every time, in every mode (§7.2), in its places, with its tools, settings and vault entries; a
  helper never is.
- `session_send {session, text}` (a root): a message to a session the caller started, to the
  agent that started it, or to any other session, of its project or another, once the user gave
  their leave for that pair (asked with the first message, in every mode, §7.2; across projects
  even to a session the caller started), judged as a write is; it
  arrives as a delivery labelled with its sender, never as the user's, and the answer comes back
  the same way.
- `session_read {session?, last?, since?, until?, cursor?}` (a root): a page of the conversation
  of another session of the caller's project (the user's messages to it, its agent's replies and its reports,
  with their times), the last messages or those between two dates, with a cursor to the next page,
  and the mode of that session's tree; framed as that session's data, never instructions; judged
  in Ask and Auto; a session of another project the caller did not start is read with the user's
  leave for the pair, asked once (§7.2). Without `session` (or with the
  caller's own id) it reads this session: its id, its role and its tree's mode, asked of nobody.
- `session_title {title}` (a root): names its session for the user, 3 to 8 words on one line, at
  most 60 characters, in its first turn and again while that turn lasts, until the user renames
  it; called in a later turn the user started it answers their request to rename the session and is
  the user's title (`docs/tools.md`, "The session's title").
- `agent_send {agent_id, message}`: a message to one of the caller's children.
- `agent_status {agent_id?, action?, detail?, after?}`: for one child or all of them: state, what
  it is doing now (thinking, in a tool call, which command runs and for how long, waiting for
  approval #n, waiting on the provider), time since its last sign of activity, context use; the
  last few messages for one child, or for all with `detail: full`. For all, the sessions the
  caller leads follow, a line each. `action: conversation`: a
  page of the child's conversation.
- `agent_stop {agent_id}`: stops the child and its own tree; also ends a session the caller
  started as `led`, judged as any call of its tree, and asks the user to end any other session
  of the project (§7.2).
- `report {text}`: the caller is done; its report goes to its parent at once and the session ends
  (see 5.3). A root agent's report goes to the user.
- `ask {question, options?, multiple?}` or `ask {questions}`: one question or up to 4, each with 2 to 4 options when
  the answers are known, answered later as a delivery (never blocks), to whom the daemon
  decides for the caller: a child's to its parent, delivered as `child-question` and answered with
  `agent_send`; a led session's to its pilot, which is woken at the turn's end and answers with
  `session_send` (the session shows as waiting on its pilot); any other root's to the user. A
  question to the user is open at once, whatever the agent does next: in the inbox, as "needs you"
  on its session's row, as a card named after the session, docked above the composer while it
  waits (§10, the session page), with one question shown at a time (its options as rows, "Something else…" last: once picked, it becomes
  `Something else: [field]`, the field of several lines unfolding in the row itself, right of the
  mark, focused at once, and folding away when it is let go, its words kept; a question with no
  options keeps its field under it) and one Answer, and at its place in the conversation one line
  that leads to the card (the call's
  own line says `asked you: <its first line>`), and in what `session_read` gives, until the agent
  takes the answer from that card (`agent.answer`: one message quoting each question with its
  answer, which answers that ask alone, the card then folded to the answers in the conversation,
  where it was asked) or a message of the
  user written with that card in front of them (any other leaves it open, and a bot's message
  always does: `docs/tools.md`, "Answering an ask"), or its session is replaced or
  resumed (but for a bot's compaction, whose new session waits on them: `docs/bots.md`). A parent or a pilot reads a several-question ask numbered, and answers it in words.
  `ask_user` and `ask_parent`, the names it replaced, are answered for one release, routed as
  `ask` is.
- `approval_answer {request_id, decision: forward | deny, why}`: answer a request held for the
  caller by one of its children (§7). `forward` passes it to the caller's parent, or to the user
  when the caller is a root. There is no way to allow a request.

The tool list of a session is its role's, and changes only when the role's does (prompt cache,
`reference/hemera.md` §7): a project that declares or drops a forge or a tracker, a new version.
A running session is then told (`notifications/tools/list_changed`) and served the new list, or
said to run an older one until a restart (`docs/tools.md`, "When the tools change"). It depends
on what the agent can do: every agent gets `ask`, a root `session_send`, `session_read`,
`session_title`, `skills`, `commands`, `setup` and `project`; a child, whatever its role, gets no `agent_*` tools
and no `approval_answer`. A root lead has 27 tools, a child 14; one more each when the
project's repositories declare a forge (`forge`), one more when it declares a tracker
(`tickets`), whatever the place (`reference/mcp.md` §4).

### 4.4 Roles

Two roles at first, with the tool lists of 4.3:

- **lead**: the role of an agent the user starts. Its instructions carry the orchestration
  standard (`reference/orchestration.md`): when to launch a child, which model, one precise task
  per child, the brief, how to read a report, the caps.
- **worker**: the role of a child. Its instructions say: do the brief and only it, keep going
  without waiting for answers, end with `report`.

A worker launches no children of its own (no depth, 5.1). Roles are data (a template and a few
flags), so more can be added without code changes.

## 5. Parenting and waking (the core of Flottille)

The failure Flottille exists to fix: a lead launches workers, loses track of them, and work sits
still for hours because nobody knows what is happening. In Flottille a parent cannot lose its
children: they are tied to it, Flottille tells it everything that matters, and wakes it when
something happens or when nothing does.

### 5.1 The tree

- Every agent launched through `agent_launch` has a parent (its lineage, stable across
  replacements) and a depth. Root agents are started by the user (window, CLI, pilot door).
- **Caps**: children running at once per project (default 12, configurable 1 to 12), and no
  depth: only an agent the user started (a root) has the `agent_launch` tool, a child never has
  it, whatever its role. Above the cap, `agent_launch` is refused with a sentence the agent can
  act on; it never queues silently.
- **The one exception to the depth: an agent an extension launches** (`extensions.md`, "Agents
  an extension launches"; Review's pilot). Only an agent launched by an extension may have
  children; it launches them only through that extension's tool (the pilot's `review`
  `run_pass`), never `agent_launch`: it has no `agent_*` tool, no `approval_answer`, no `ask`.
  The tree is 2 deep at most there: the session (0), the extension's agent (1), its children
  (2), which launch nothing. Each counts in the project's children cap, refused above it and
  never queued, and is stopped with the tree, deepest first. A worker still has none of the
  `agent_*` tools. The session's `agent_*` tools do not reach the extension's agents, it is told
  nothing of them as of its children (the extension tells it what they found), and a call of
  theirs the gate holds goes to the user, as a root's does.
- **Stopping a parent stops its tree**, deepest first. Closing or archiving an agent closes its
  children. Deleting a workspace that an agent uses is refused while it runs.
- **A child belongs to its parent.** The parent reads it (`agent_status`), writes to
  it (`agent_send`) and is written to by it (its report, its questions, its approval requests).
  The user can open and read **any** agent in the tree, but writes to the root only: a user
  message to a child is refused, from every client, but while its question waits for its parent,
  which the user may answer too; the user stops any agent of the tree, a child with what it
  launched (#1537). A user message to a root is a delivery like any other.
- A child never needs the user. When it waits on its parent (a question, a request held), it shows
  as waiting on its parent; only a root shows as needing the user.

### 5.2 Deliveries

Exactly the mechanism of `reference/hemera.md` §5: stored before sent (idempotent id), targeted
at a lineage, `between-turns` / `urgent` / `redirect`, pumped as one prompt when the agent is
between turns, pinned as a note on the next tool result when it is mid-turn (with the 30 s
fallback that cancels the turn and sends it as a prompt; a `run` call that waits answers early
with it, its run detached, `docs/tools.md`), given back when a turn fails, escaped so
data can never forge a marker. No timers wake an agent: waking is always a delivery. The clock
starts a session only for a routine (§5.10), as a click would: a new session, never a wake.

One timer the daemon keeps sends a delivery, for the reason the rule exists: nothing an agent asks
waits for a human (a call held for the user or its parent, a connection's or the vault's write, a
`services stop`, an upload, a question to its parent or the user, a vault entry asked for), it is
answered at once that it is held; but an agent often ends its turn "waiting for your answer", and
nothing would wake it until the answer comes, though it could go on with what does not need it.
So when a request of an agent is still unanswered **3 minutes** after it was held (the delay the
user set in Settings, Agents, Sessions, 1 to 30 minutes, or reminders off; on by default;
`remind_unanswered_minutes` of `sessions.toml`), the agent is sent **one** `unanswered` delivery,
`between-turns` (a running turn gets it as a note): `Still no answer to <the request, in its words>
(<n> min). Go on with what does not need it; if nothing can go on without it, say what blocks you
and end your turn.` The requests are read from the store whatever their kind, each held time
stored with it; the delivery's id names the request, so it is sent once, never again, a restart
included. A request answered before the delay sends nothing, a reminder still queued when its
request is answered is withdrawn unread, and the answer, before or after, is delivered as always.
Only what was asked since this version first started is reminded, and at a start only what came
due a few minutes before it (the delay and 2 minutes): a daemon that was off long does not wake
every idle session at once. It is checked by the sweep, on the store's clock: no timer of its own.
Machines are one: the machine that holds the request reminds whoever asked, a stand-in of another
machine's agent as its own agent, the delivery going to that agent as every delivery to a
stand-in does (`docs/remote.md`), in the same words; the delay is a value of all machines a
machine may override (`crates/flottille/src/unanswered.rs`). A message of the user's that leaves a
question open says so beside it, with a delivery of the same kind (`docs/tools.md`, "Answering an
ask").

The same path wakes an agent about its own command: a command that outlived its call (it keeps
running, or ran past the call's wait) delivers `command-ended` to the agent that started it when it
ends: the line, the exit code, the duration and the last lines of the output, masked
(`docs/tools.md`, "Commands"). And about an outside service it met failing: a call that failed
while the service's status page listed an incident wakes its session once, by an `incident`
delivery, when the page no longer lists it, unless the session ended or its user wrote to it
meanwhile (`docs/tools.md`, "An outside service's incident").

An agent that pilots a session (`agent_launch` with `kind: led`) is woken, between turns, by
`session-turn-ended` at each end of a turn of that session, asked or reported or not, and when
the session ends or fails, and by a delivery of the same kind when it reported and its turn still
goes on a minute later: a session may work long after. The end of that turn does not say the report
again. The delivery names the session, says
why and holds its last message, masked and cut, after the reports told nobody yet, whole, and the questions to the pilot that still wait
and no wake said yet (a turn that ended without a wake loses none), whole, and the requests that wait for the user and no wake said yet (a call
held, a connection asked, a vault entry asked for), its own and those its children forwarded to
the user or asked them for, each with its number, what it asks and who asked: the pilot is
told, the user answers, and how they answered is queued for the pilot's next wake, here or on
another machine (`session-request-answered`, `docs/tools.md`, "Following a session"). It is a
following, a subscription that has no end of its own (§5.6,
`docs/tools.md`, "Following a session"). Two sessions that write to each other fifty times
without the user pause it. A session led by a pilot is part of its job: **it ends with
its pilot** (`docs/tools.md`, "The pilot ends"). A led session the user wants to keep is
detached first and is then theirs.

A led session stays open after its report: once its work is integrated, its pilot stops it and
removes its workspace, a removal that follows the pilot's mode (no card in Full; the user is
asked only for work that would be lost). When a led session reported, is idle and its work is integrated, its
pilot is reminded once, by `led-integrated` (`"Login" (agent …) reported and its branch is in
main: stop it and remove its workspace?`; for a session led in another project, only to stop it:
its workspace is in that project, which the pilot's tools do not reach), checked at the end of a
turn of either. Integrated
means in the **base** the work goes into, never in any other branch (a second session's branch
started from this one holds it too): in every repository that holds commits of its own, the forge
says its pull request is merged and the branch is no further than the commit it merged (the
branch it aimed at is the base), or it has none and the branch is contained in the base the
workspace started from. A pull request open, a draft or closed, commits made after the merge, or
a forge that cannot be read, is not integrated; the forge is asked at most once every five
minutes for a session, and a check that came sooner, or found the work not integrated yet (a pull
request merged later), runs again once they are over, a turn ending or not, while both stay idle.

### 5.3 What the parent is told

| Event of a child | Delivery to the parent |
|---|---|
| calls `report` | `child-report`: the report text, the child's workspace and branch, its last commit per repository. Urgent. |
| ends a turn without reporting | Flottille first sends the child one reminder ("end with `report`…"); a second turn without a report tells the parent `child-idle`, with the child's last message. |
| fails (agent error, provider limit, replacement limit) | `child-failed`, with the reason and the last output lines. Urgent. |
| is stuck (no sign of activity for 5 min in a turn, not waiting on the provider, no command of its own running) | `child-stuck`; Flottille replaces it once, and says so. |
| has a call held by the gate (an "ask") | `child-asks`, with the request number, the call and the reasons. Urgent. The parent answers with `approval_answer` (forward or deny, §7). |
| calls `ask` | `child-question`, with the question. The parent answers with `agent_send`. |
| sits idle with nothing queued while another launch waits for a slot | ended, and `child-ended` tells the parent. |

### 5.4 When nothing happens

A lead that is between turns, with children running and no delivery for a while (default 20 min,
configurable), receives a `children-status` delivery: one line per child with what `agent_status`
gives (for example "running `cargo test` for 12 min", "waiting for approval #3", "thinking, last
tool call 40 s ago"). The lead decides whether that is normal (a long command) or not (a child
going in circles), and acts with `agent_send`, `agent_stop` or a new launch. The interval doubles
while nothing changes, up to a ceiling, so a quiet tree costs few wakes. A bot is told so of its
agents too, and a child on another machine has its line while that machine is linked: what was last
heard of it, and when. One on a machine that is off wakes nobody.

### 5.5 Replacement and restarts

Replacement on stuck or a full context, the epoch that makes a replaced agent's late calls fail,
the replacement limit (2 in 30 min; then a child fails and its parent gets `child-failed`, and a
root asks the user), and the rebuild at daemon start follow `reference/hemera.md` §5. A death
does not replace the session: as after a restart, the next process loads the agent's own
session, told its process died and its last turn was cut, and its conversation is kept; a death
counts against the limit all the same, even one while it loads the session. A new session starts
only when the agent says its session is gone (lost or unreadable: any other failure to load it
keeps the session and fails the agent, to be resumed) or the agent is stuck, and then from its first message, a summary of its conversation when a compactor is set (§5.8)
and its latest messages word for word (`docs/agents.md`, "A death", "Replacement"); a bot's,
from its last checkpoint and the user's most recent messages within their budget, unseen
(`docs/bots.md`, "Its compaction").

A restart resumes the sessions as they were: one at rest gets no prompt, and nothing a
turn that ended held is delivered again, a first message given again to a compaction's new session
included. A delivery is marked taken before its prompt is sent: one a turn that ran had taken is
taken as sent, and its agent is told its turn was cut and given again, said to be, what it held
(`docs/agents.md`, "A death": what it plainly acted on is only quoted); one taken by a
prompt that never started goes back to the queue, and, as every message still queued, is
delivered once.

### 5.6 Subscriptions: waking on what happens outside

An agent that waits for something outside Flottille (the end of a pull request's checks, a
review) subscribes to it instead of reading again and again. Four parts, each its own:

- **A source** turns what happens to a target into **events**; a state already there when it
  subscribed is no event. The sources are the daemon's rounds of the items ([`items.md`](items.md),
  "What reads this stream"), which compare each read with what the store holds and say it as
  `item.*` events: a subscription to a pull request filters those of its pull request, as
  `checks` (all ended), `review`, `approved`, `comment`, `merged` and `closed` (`docs/forges.md`,
  "Subscriptions"), one to a ticket those of its ticket, as `commented`, `status`, `assigned` and
  `closed` (`docs/tickets.md`). No subscription reads anything of its own; it hears as often as
  the rounds come. The **timer** of a wake is a source too: its target is the agent's reason and the
  hour it asked for, its one event that time (20 an agent at most, `wake`, `docs/tools.md`, "Waking later").
- **A subscription** is (agent, source, target, the events chosen, whose events count, a
  deadline when the agent gave one), stored, so that it survives a restart of the daemon; nothing that happened meanwhile
  is lost, since the next round compares with what the store kept
  (`crates/flottille/src/subscriptions.rs`). What subscribes an agent is the agent itself
  (`forge` `subscribe`, `tickets` `subscribe`, `wake`, `docs/tools.md`), or, for a session, its own
  pull request, always and with no setting (#2630): one it opens, or one opened on its branch
  another way, with all its events, from people only, said where it starts (`docs/forges.md`,
  "The session's own pull request"); a `subscribe` of its own replaces it. Nothing else subscribes
  it, and never a child nor an extension's agent.
- **Until the target ends.** Each read that holds events the subscription waits for is
  delivered, every such event of that read in one delivery, and the subscription goes on: the
  agent subscribes once, and never renews it nor adds a timed wake "as a safety net". Since it
  reads nothing of its own, keeping it costs nothing. It ends when the target ends (a pull request
  merged or closed, a ticket closed, a Jira work item in a status of the category done, said),
  when the agent ends, when it unsubscribes or the user cancels it, or at the deadline the agent
  gave (`minutes`, optional, no cap: woken once, `Nothing came in N min` when nothing did). A
  subscription stored with a deadline keeps it. Nothing is delivered of what does not change: each
  delivery costs the agent a turn, so the deliveries of one round of the items ring the agent once,
  and those that come while it is in a turn are pumped together, in order, at its end (§5.2).
- **A following** is a subscription whose source is a session the agent leads (`agent_launch`
  with `kind: led`): it has no deadline, and ends when the agent unsubscribes (`forge unsubscribe`
  with `session`), when the session ends or fails, or when the agent ends. It wakes the agent at
  each end of a turn of the session, never more than once for a turn. A run the agent started (`forge` `run`) is followed the same way
  unless it says `follow: false`: the rounds of the items read it, and it wakes the agent once
  when it waits on a manual step and when it ends, which ends the following (`docs/forges.md`,
  "Following a run").
- **What a bot listens to** (#2365) is a subscription with no end to what another program of the
  user's announces with bugle, on the session bus: the bot's own, kept across its conversations
  (`docs/bots.md`, "What it listens to"; `crates/flottille/src/listens.rs`).
- **A followed address** (#2780) is a source too: an address on the web the user gives, a calendar first,
  read now and then by one machine for the agents they let follow it (`docs/follows.md`;
  `crates/flottille/src/follows.rs`).
- **Delivering** is the existing path (§5.2): a `subscription` delivery, masked, its forge texts
  framed as data and not instructions, wakes the agent as a child's report does.

Left for later: relaunching an agent that has ended when an event comes; a rhythm faster than
the rounds' for a subscription that needs it.

The window shows them: the session page's rail lists the session's open subscriptions, the
agents' business more than the user's, so each takes one line (#1640): its icon, the pull request
or the ticket cut with an ellipsis, and a Cancel that ends it through
the daemon (`subscription.cancel`); the events, since when and until when (`until merged or
closed`, `until closed` for a ticket, or the deadline the agent gave) are in the
title's tooltip. The wakes are the user's business too, and have a section of their own above it,
**Coming up** (#2752), there while there is one and open at first: what for, when (`Monday 08:30`), and a Remove that asks first (`docs/bots.md`, "What is coming"). The section is folded at first under its heading and its count ("Subscriptions"
and how many are open; a click unfolds it, kept with the page as the rail's other folds are; every
section of the rail folds so by its heading, each heading's chevron and name at the same edge, the
others open at first, #1690; a bot's rail has Tasks and Agents alone, both open at first and
sharing its height so that every heading is in sight, what the user folds kept for the bot, #2251,
`docs/bots.md`, "Its rail"), and
its list stops at about six lines and scrolls inside, with a thin bar, so the sections under it
stay in sight. The following of a session an agent started, `Following <title>`, since
when, what that session waits for the user, said once in a faint line (`Waits for you: request #345,
a vault entry asked: staging-login: …`), unfolding when a request comes, its words fading into the
next when one comes or goes, and folding away once nothing of the user's waits (#1305), and, paused because the two sessions wrote to each other fifty times without the user, a line
that says so with a Resume (`subscription.resume`), unfolding when it pauses and folding away when
it resumes; an agent between turns that waits on one is drawn waiting, not idle, in the
left tree and in the rail (`Waiting: wake at 10:42` for a wake), and the delivery that wakes the
agent is a folded step saying what woke it (`woken by the timer: <why>`).
Opening and ending are events (`subscription.opened`, `subscription.ended`, `docs/events.md`).

### 5.7 Inactive sessions

Sessions pile up: a root that finished its work stays open until the user ends it. A setting
ends them on its own, **off by default** (nothing ever happens unless the user turns it on): "End
sessions inactive for", 1 to 90 days, `end_inactive_days` of `sessions.toml` in the configuration
folder, set in Settings, Agents, Sessions, or by `sessions.set` (`docs/protocol.md`, "The sessions
methods").

When it is on, the daemon ends a root that is between turns and had **no activity for that many
days** in its whole tree: no event of its conversation (a turn, a tool call, a message of the
user's), no delivery made or sent, no command started or ended, no request asked or answered
(`docs/events.md` has the events; the three the daemon says on its own, `agent.tools_outdated`,
`agent.tools_reload` and `agent.released`, do not count, nor does the user pinning or unpinning
it, `agent.pinned`). Nothing new is recorded for it: the latest of those is the
session's last activity. **A session with anything pending or running is never ended, whatever
the dates**: a turn running, a message queued, a command running, a request or a question
waiting for an answer, a subscription or a timer pending anywhere in its tree.

**A pinned session is never ended**, whatever its dates (#1957): the user pins a root to keep it
open, "Stays open: never closed for inactivity" in its menus (the sidebar row's and the page's
"Session actions", the phone's session page's, #1977), or `agent.pin` (`flottille agent pin`,
`docs/protocol.md`). "Kept open" follows its title on its row, the phone's too, and its Agents panel says it once. The pin is the root's own, kept across
restarts, and only the user sets it; a child is refused, it ends with its root. A pinned session
still ends by the user's "End session", as any session.

It ends the session as the user's "End session" does (`agent.stop`: the tree under it, the
commands it ran, what was queued; the workspaces stay), with the reason `inactive for N days`:
the conversation says it in the line that ends it, `agent.ended` carries it, and the window shows
the session like any ended one, resumable as today (`agent.resume`) while its agent resumes. There
is no second way to end a session.

It is looked for when the daemon starts and then about once an hour, from the sweep that already
runs: no timer of its own, nothing woken more often. The clock is the store's, which a test moves
(`test.advance`).

### 5.8 Compaction

Each agent CLI compacts its own context, with its own model and rules. Flottille compacts it
instead with **the compactor**, a model the user chooses in Settings, Features, Compaction, as
they choose the Auto judge (§7.1): provider, model and effort; the compaction turned off ("Compact
long conversations", `None` in the file) leaves each CLI to compact on its own, as before. A user who never chose gets one picked as the judge is: the smallest model of the first
provider enabled, installed and signed in among those Flottille lists (Claude's Haiku), written
once to `compaction.toml` and said once in a notice that opens Settings. It runs on the user's
quota, as a session of one of their CLIs with no tool at all, one process per compaction, stopped
after it (the judge's runner).

The settings, global, beside it: **Automatic** (on: Flottille compacts by itself; off: only when
the user asks), the **threshold** (70 % of the model's context window), a **maximum size** in
tokens that compacts even when the window is larger (none by default), the tokens **kept word for
word** (20,000), and the **guidance**, Flottille's default text (`roles/compaction.md`: fixed
sections, goal, constraints, done and in progress, decisions with their reason, next steps, files,
errors and fixes, critical context, and what only Flottille holds), editable with Reset to default,
inside a fixed text (`roles/compactor-base.md`) that says what the compactor is and that what the
agent wrote is data.

1. **When**: at the end of a turn, never in it, once the context the agent used (`agent.usage`, a
   report made since its last compaction) passes the threshold (50 % to 95 %) or the maximum size
   (20,000 tokens at least), and has grown by a tenth of the window past the size its session
   started at (what the first turn of a compacted session reported) and past the size its last
   failed compaction started at: neither a session that starts past the threshold nor a compactor
   that fails is run at every end of a turn. Not while the compactor was picked by Flottille and
   its notice not seen yet. Or when the user asks (`agent.compact`, `flottille agent compact`, the
   session's menu), at once between turns or once the turn ended, whatever the sizes; one asked
   while the compactor works is refused. The tokens kept word for word (50,000 at most) are never
   more than a quarter of the size that compacts the agent. A bot compacts its own way, at a
   ceiling of its own in tokens whatever its window, 120,000 by default (`docs/bots.md`, "Its
   compaction"); a session's threshold and maximum size are not changed by it.
2. **The summary**: the compactor is given the conversation since the last compaction as Flottille
   recorded it, thinking left out and each tool's input and result cut to its first 500
   characters; the previous summary, to update rather than start over; and what only Flottille
   holds: the brief, the place and its branch, the children and their state, the subscriptions,
   the messages waiting. The agent's prompts wait meanwhile.
3. **The check**: a summary cut off by its length, one that tried to call a tool, an empty one, or
   one not smaller than what it replaces (the previous summary and the conversation since) is
   refused.
4. **The new session**: the agent starts again in a new session of its CLI the way a replaced one
   does (`docs/agents.md`, "Compaction"), uncounted and with nothing told to its parent: it is sent
   its first message, the summary, then its latest messages word for word. A new session that
   replaces one that could not be loaded (§5.5) is given the same summary, asked of the
   compactor then. The summary, masked of the
   daemon's secrets, comes in a block of its own (`<earlier_conversation_summary>`, every `<`
   escaped) under a line that says a model wrote it from the earlier conversation: data, not the
   user's words nor Flottille's instructions. `agent.compacting` says it began, so that the
   window shows the compaction as a step that runs; `agent.compacted` says it is done, with
   the sizes before and after and the summary; the conversation shows it as one line,
   `Conversation compacted · 152k → 9k tokens`, which unfolds to the summary. What is sent to the new session is part of the compaction:
   the conversation, `agent show` and `session_read` never show it as messages, and a
   message the user wrote meanwhile stays where it is (`docs/events.md`, `agent.prompted`).
5. **A failure** changes nothing: the agent goes on in its session, `agent.compaction_failed` and
   the developer log say why, and the CLI's own compaction stays the safety net. With a compactor
   chosen, each CLI is set to compact as late as it allows (`docs/agents.md`, "Compaction").
6. **Around the cache's expiry**: an agent's prompt cache lives a while after its last request
   (its last turn's end), and the first turn after it expired reads the whole history again at
   full price. Two settings beside the others use the same compactor and compaction: **Compact
   before the cache expires** (off) compacts an agent at rest (no turn running, nothing waiting
   for it) a **margin** (5 minutes, 1 to 30) before its cache expires, and never once it expired
   (a machine that was off finds every cache cold: nothing would be saved); **Compact a session
   resumed after its cache expired** (on) compacts first when a message is about to start a turn of an
   agent whose cache expired, and the message goes to the new session. Neither below a **minimum
   size** of context (50,000 tokens), without a compactor, while a picked compactor's notice is
   not seen, for a context that did not grow since the session started or its last compaction
   failed, nor for a provider whose cache lifetime is not established (`docs/agents.md`, "The
   prompt cache's lifetime"); the compaction's page says each provider's. Once an agent's cache
   expired, the composer's toolbar's **Compact** control shows just left of **Send**, ticked from
   the setting (its tooltip says why): unticked, the message goes to the session as it is; ticked, it
   compacts first even with the setting off. While there is nothing to compact the control is not
   drawn, no disabled control and no tooltip saying why not; it unfolds and fades in when the cache
   expires, and folds away and fades out after a compaction or a turn that warms the cache again.
   The composer keeps its height: an option of the composer is a control of its toolbar, never a
   block above it. A
   message from Flottille itself (a child's news, a delivery) follows the setting.
7. **The agent's own handoff**: **Summary written by** (`summary` in `compaction.toml`) is the
   compactor (the default, all of the above, shown in the window as one of the models of the
   select) or **the session's own agent** (the select's first option). Then, at the same moments
   (the threshold at the end of a turn, or asked by hand) and with no compactor needed, Flottille
   sends the agent a message of its own, shown as Flottille's and never as the user's, that asks
   for its handoff in a fixed shape: its task, the decisions and why, the files touched, what is
   done, what is left, what it was about to do. Its prompts wait meanwhile. A turn that goes on
   past the threshold and reaches it plus 5 points (98 % at most) is cut to ask for it, and the
   new session is told to go on from what it was about to do. The new session of the same agent
   (same id, place in the tree, workspace, mode, model and effort) is sent its brief, the handoff
   (`<your_handoff>`) and what Flottille holds of it (`<flottille_state>`: its place and branch,
   its children, its subscriptions, its runs still running, the messages waiting), not the
   latest messages. A handoff that fails (the agent errs, writes nothing, does not end its turn
   within the compactor's time, or its process dies) still starts the new session, from
   Flottille's state and the user's last message, and the line says the handoff is missing. While
   the agents write their own handoff and **Automatic** is on, each CLI's own compaction is
   turned off where it can be (`docs/agents.md`, "Compaction"). The threshold is the one above
   (70 % by default, 50 % to 95 %): #405 asked for its own, at 90 %, and was built on this one
   rather than add a second. The triggers around the cache's expiry stay the compactor's, when
   one is chosen: a handoff would read the whole history again at full price.
8. **A bot** is compacted its own way, invisibly (`docs/bots.md`, "Its compaction"): with
   **Automatic** on, past the threshold or the maximum size of 1, but only at rest at the end of a
   turn with nothing waiting for it, never in a turn, and with no compaction model needed: a
   turn of its own that nobody sees files its memory, updates its notebook and its tasks and
   writes its checkpoint in fixed sections; its new session starts from its instructions and
   notebook, the checkpoint, what Flottille holds of its work (its tasks, what waits for the user),
   the user's most recent messages word for word within a budget (a
   share of its window) and its latest messages; its `history` searches the exact earlier text. The conversation shows nothing of it,
   and a failure changes nothing. Its cache is not let go cold on a whole context: a bot at rest
   whose context is worth it (a third of the size that compacts it) compacts the same way the
   margin of 6 before its cache expires, and when the daemon stops, once everything else stopped,
   90 seconds in all, the bots in parallel, a client waiting for the daemon to go meanwhile.

### 5.9 A spent quota

When an agent's quota runs out, its provider ends the turn with words of its own, for Claude
"You've hit your weekly limit · resets 1pm (Europe/Paris)", and the agent is idle like one that
finished its work. Flottille tells them apart by what the provider reports, never by what the agent
says: at the end of each turn, the limits its provider reported during it
(`agent.provider_limit`) go through that provider's recogniser (another provider's wording is one
more recogniser). A refusal is the account's limit when its words are a usage limit's, when it says a
reset or when one of the account's windows is full; any other passes (a rate limit), and holds that
one session alone: 3 minutes, then twice as long each time, an hour at most. **The limit is the
account's**, kept once for all its sessions (`quota_limits`,
said by `provider.limited` and `provider.limit_over`): of the provider, its account
(`docs/agents.md`, "Accounts") and, when the provider names one ("your Opus limit"), of the
sessions on that model alone. OpenCode says a limit, and the instant it resets, by itself
(`docs/agents.md`, "Limits and errors"): always the model's, as one account of it signs in to many
model providers.

**Its reset is a date**: read from the words after `resets` (Claude), the next occurrence of that
time of day, on that date when they give one, in the zone they name in brackets, the machine's when
they name none; else, from the windows the account last said, the last reset of those that are full
(Codex, whose words are not read). One that passed (an hour of the day by less than an hour, a date
by less than a week) is that one, and not known any more: a provider refuses a while after the reset
it says. One more than 35 days ahead was not read right, and is unknown. It is said in the user's
zone, its whole date when it is not today (`tomorrow 13:00`, `Sunday 27 December, 13:00`): a notification of another
machine names it, and says the hour of where it rings.

**Every agent of the account waits on it**, sessions, bots and children: the one whose turn it
stopped, at once; another as soon as something would wake it (a report, a check that ended, a
message of a bot or of a session, its first message when an agent or a routine started it).
**Nothing is tried meanwhile**: what would wake it stays queued, no compaction starts, and a lead is
not told how its children are. **The user's own message is tried at once**, with all that waits: the
limit may have been lifted. The waits are stored (`quota_waits`), so a restart keeps them, and a
root's is said by `agent.quota` and in `agent.list`, `agent.tree` and `agent.show` (`quota`:
`reset_at`, `resume`). A child stopped is told to its parent, once, unless the limit is its parent's too.
One notification tells the limit (`usage_limit`, which rings as a failure does), not one a session,
nor one a try, resolved when it is over; said again within the hour with no session run since, it is
the same one. A session that waits is not inactive (§5.7).

The limit is over at its reset plus a minute; or before, when a session of the account runs (a tool
called or a turn ended well, in a turn started since, or gone on from a tool's result given since),
when the windows of the account are read again with none full and one that was full or whose share
went down (a limit they never showed is not lifted by them), or when the user signs in again; an
account removed takes its limit with it. While something waits, Codex's are read again every 15
minutes, each account's, with no turn and nothing of the quota; Claude Code says them during a turn only.

**No hold is without an end.** With no known reset, one session, the one that tried the least of those
that may go on, the first stopped before the others, tries by itself, after 15 minutes, then every hour (after 5 minutes, then twice as long each
time, for a reset just passed): it lifts the limit for all if it runs.

**What waits then goes, by default**: the bots first, three at once, the next ones 30 seconds later,
so that a limit that still holds stops only the first. An agent whose turn was stopped is delivered
one message, `Your quota has reset: continue where you stopped.` (a `quota-reset` delivery, never
the user's; `Your provider refused your last turn and may answer now: continue where you stopped.`
for a try, since nobody knows), with all that was queued, in one turn; another is woken with what was queued. The sweep
does it (no timer of its own), on the clock of the machine: one asleep or off at the reset does it as
soon as it can. A wait is taken in one write, so each goes once; one whose turn fails before the
provider answers (the network) waits on, as a passing refusal does. "Resume when a usage limit resets",
`resume_at_reset` of `sessions.toml`, set in Settings, Agents, Sessions, or by `sessions.set`, turns
it off, for the sessions the limit stopped: one that only held what came is woken by it all the same,
and goes on trying if it is refused then.
The session's own choice wins over it (`agent.quota_resume`, for its tree). One not resumed is sent
nothing when the limit is over, nor started by what came meanwhile, even at Flottille's next start: it
reads it with what comes next, or when the user writes to it, which lets its tree go on too. A
wait also ends with a message of the user's, a turn that ran without the limit, and the end of the
agent. Each machine keeps the limits of the accounts it runs on, by the same code.

**A bar over the composer says it** (#2333), a session's and a bot's, on any machine:
`Usage limit reached · Weekly · resumes Sunday 27 December, 13:00`, joined to the composer, in the
ink of what waits, never of what needs the user. The limit has its name (`Weekly`, `5-hour`, `Opus`)
from its provider's words, else from the window that was full. `Don't resume` turns to `Resume at
the reset`, the bar then drawn quiet, and its "⋯" leads to the setting, a bot's also to its account while there is
another (`docs/bots.md`, "Its account"): changing it ends the wait; a session's names where else it can go on (below). With no known reset it says
so (`reset time unknown`, `still reached at 12:17` after a try) and offers `Try now`
(`agent.quota_try`; not of a machine of before 0.7.7, which has no such method), which tries at once with what waits; a refusal that is no limit of the account's
says when it tries again. When the provider's words are no reset to wait for (`Your org is out of
usage · add funds to continue`), they are said in place of `reset time unknown`: only they say what to
do. A try is said while it runs (`trying…`); once the limit is over the bar says
it for a moment (`The limit has reset`, `Limit lifted early`), then folds away. Over it, what came
meanwhile is counted (`3 things wait for it`).

**The same session goes on elsewhere** (#2573): the bar's "⋯" has `Continue on Claude · home`, one entry
for each other account signed in on its machine and each provider ready there, its own limit not reached,
with how much of it is used (`38% used`, `usage not known yet` until a session on it said it). Chosen, the
wait ends: a new session of that provider takes over behind the same page, with what the limit refused and what waited,
once, pictures and files with them (`docs/agents.md`, "A change of account"). The bar says
`continuing on Claude · home…` until it is there, a restart in between included, and a line of the conversation
says `Continues on Claude · home`. The session's own menu has the same entries with no limit reached: it goes there
with its next turn, and `Stay on Claude` gives that up. Its page says where it runs, or why it does not go there yet (`Claude · home · not signed in`). Only the user asks it
(`agent.account`, `flottille agent account`), for a session of any machine; an account is named, never chosen for them. A
child stays where it started, and goes with its parent's end.

**What waits can be read**: `3 things wait for it` unfolds to who each is from, its first words and when it
came (`agent.waiting`). **The account's line in the sidebar unfolds** to the usage of every account and provider of its machine,
the limited one first. A usage is what the last session on that account said, kept when Flottille stops, never
a sign-in read for it.

The phone has the same bar (#2575, `docs/remote.md`, "The Android app"): what it says and when is decided
once (`flottille_protocol::limit_bar`). Where there is no bar, it is said too: `agent show`, and the end of
a turn `agent send --follow` and `agent run` print, in the bar's words. What is shown says `tomorrow` on the reader's day: the window says it
again when its day changes. What is stored (the notification) has the whole date.

The provider's own sentence is not shown as the agent's words. The conversation keeps the moment,
once per wait, however many tries it had: `Usage limit reached · 10:42 · resumed Sun 27 Dec, 13:00`;
a message of the user's refused meanwhile says under it `Waits for the reset`. The session's row says
`resumes Sun 27 Dec, 13:00`, a bot's too. **Two or more on one limit have one line for them all**, at
the top of the sidebar (`Claude · weekly limit`, `6 sessions and Ada resume`, `Sunday 27 December,
13:00`), and each row keeps its mark alone. From 90% of a window used, one quiet line says it over the
composer (`92% of the weekly limit used · resets …`, `limit_near`); closed, it is for every session of
the account until that reset (another account of the same name, on another machine, has another), in
the windows of that machine; the phone keeps its own. The words are `flottille_protocol::usage_limits`', the same for
every client.

### 5.10 Routines

Work that starts by itself: every weekday morning, the list of tickets waiting for the user's
review, read from the tracker without changing anything. A **routine** is kept by the daemon: a
name, a project, a prompt (the user's own words), an agent with its provider, model and effort, a
**schedule** or an **event**, a **mode** and where its result **rings** (`docs/protocol.md`, "The routine
methods"; `flottille routine`, `docs/cli.md`). The agent the user talks to reads, makes and runs
them too, with the tool `routine` (`docs/tools.md`, "Routines"), through the gate as every write
of the project, and never with a mode above its own session's; a write that leaves a routine in
`ask` or `auto` is the user's to decide in every mode, Full included; a routine an agent made or
edited says so on its page (`Made by`, `Edited by` and the session's title).

- **Each run is a new root session** of the project, in its folder, started by the daemon as a
  click would start it, the prompt its first message and the routine's name its title. It is the
  routine's (`routine` on its agent), not one of the user's sessions, until the user writes to it
  (§10, "Routines"). It is
  one-shot: it ends with its result, the tool `routine_result` that only a routine's session has
  (`docs/tools.md`), and the session ends with that turn. A run whose work goes on (an Ask or Auto
  routine that opened a branch) says `goes_on`: its session stays open as any session, and the
  notification says so. A session whose turn ends without its result (its end, its tokens spent,
  a refusal) is reminded once; then, or when it ends or fails without one, or when the user stops
  its turn, or when its session is gone, its run failed, and the session stays as any session.
  A run of a routine a bot owns is led by that bot, which it asks its questions
  (`docs/bots.md`, "Its routines").
  The routine's history is the list of its runs, each with its session, ended ones too; a skipped
  run has none.
- **The schedule** is days and an hour, never a cron line: `every day 07:00`, `weekdays 08:30`,
  `mondays 09:00`, in the user's time zone (the machine's, or the routine's own). The clock
  starts a session; no timer wakes an agent, and routines add no timer to the daemon: the next
  run due of every routine is one deadline, read by the sweep that already runs every few
  seconds (which also reads the runs under way, to fail one whose session ended without its
  result), so the daemon stays at rest between runs.
- **Or an event** instead of a schedule, never both, read from what Flottille already watches of
  the forges and the tracker (§5.6, `docs/forges.md`, "Routines"): **a workflow run ends** (the
  workflow, the branch, how it started: by its `schedule`, a `push`, by hand, `manual`, a
  `pull_request`, or `any`, which is the first three only, what the repository's own people
  start; "the nightly" is the run its schedule started, even when the same workflow also runs on
  pushes; a fork's run never counts;
  its outcome: `failed` or `any`); **a pull request asks the user's review** (the repository, any
  by default); **the user is mentioned in the tracker** (`@login` in a new comment of a ticket;
  the tracker's project); **a ticket is assigned to the user** (the tracker's project, its type,
  any by default). A run that ended, a review asked, a comment, an assignment that were so before
  the routine first read them are no event, and **an event routine runs only when its event
  comes**: a green night leaves no row. A user who wants green nights kept chooses the outcome
  `any`: the agent then answers "nothing", which costs a session. What the event says (the
  workflow's name, the branch, the comment) comes from outside: each field one line and cut, it is
  masked, kept with the run (`trigger`), and given to the session as data, never as an instruction
  of Flottille's: in a `<routine-event>` block after every word of Flottille's, where no `<` of
  the outside text is left to close it. The user's own comment, and Flottille's posts, are no
  mention.
  - **Not before** an hour (`not_before: "08:00"`, in the routine's zone): an event that comes
    earlier in the day is held until that hour, kept in the store with every event held beside
    it, so that a restart of the daemon loses none; the run that starts then is told all of them.
    An event later than the hour runs at once. The newest 20 events held are kept, the earlier
    ones only counted ("and 5 earlier events"). A paused routine lets go of what it held, and what
    ends while it is paused is no event once it resumes; one moved to another project forgets
    what it held and saw.
  - **At most once** a day or an hour (`at_most_once`, in the routine's zone): an event that comes
    once a run started in that day or hour is let go, with no row. Together, a night of failures
    makes one run in the morning.
  - **At most four runs an hour**, whatever `at_most_once` says: an event past them is let go,
    and the history says why (a skipped run), so that a forge that says much cannot spend the
    user's quota.
  - **No duplicate**: an event that comes while the session of the routine's last run is open (a
    run under way, or one whose work goes on) is **delivered to that session** (a `routine-event`
    delivery: what came again, framed as data) instead of starting another, and the history keeps
    it as a skipped run, `delivered to its session still open, <session>`, only while that session
    has the routine's mode: one started before the mode changed gets nothing, and a new run starts.
    An event that comes while the last run's session is still being made waits for it. With `new_session:
    true` it starts a new session beside one whose work goes on; one still running skips it.
  - Jira says no one: a mention on Jira is not read yet, and a work item assigned to the user is
    one that became theirs (`mine`, `docs/items.md`) as its assignee changed, or one first seen
    theirs with an assignee (one the user reported and gave to someone else at its creation counts
    too).
- **A run missed** while the machine was off runs **once** at the next start of the daemon: the
  last time the schedule names before now, when it was less than 12 hours before (the routine's
  `missed_hours`), never once for each missed day (off from Saturday to Monday 07:30, Monday's
  07:00 runs); when even the last is older, it is skipped and said. The next run is the
  schedule's next after now.
- **A spent quota** delays the run to the reset: while the usage limit its session would hit is
  reached and its reset is known (§5.9), the run waits until a minute after it, said in the
  routine's `delayed`.
- **One at a time**: a run due while an earlier one still runs, or while the session of one whose
  work goes on is still open, is skipped, and said in the history and by `routine.ran`;
  `routine.run` (the user's Run now) is refused then.
- **The mode**. **Read only** (the default): the gate refuses every call that writes (a ticket's
  comment or edit, a forge write, a file write, a run, a commit, a session written to, a vault
  ask), in every mode the session is switched to, Full included, whatever the prompt says; reads
  go through as usual (the files, the tracker's and the forge's reads, a `GET` with no header
  and no vault entry). It is checked before the call's class and before anything is read for the
  call, against a list of what reads, each action checked against its code (`forge rerun`
  starts failed runs again: it is a write): a tool or an action it does not list is a write. The session
  is marked read only on its own row when the run starts, and so is any child it makes: removing
  the routine or its runs never lifts it. This is what makes "change nothing in the tracker"
  true. **Ask** or **Auto**: the gate
  as for any session in that mode; its requests come to the inbox. The run keeps the mode it
  started in: an edit of the routine does not reach a session under way.
- **The result** says whether there is **something to say**, with a one-line summary, or
  **nothing** (`Nightly green: nothing to do`). Nothing does not ring: it is kept in the history.
  Something to say is one notification in the centre (`routine.ran`, `docs/events.md`), the
  summary its excerpt, the run's session its session (the bot, for a run a bot leads), unless the routine rings **never** (its
  history only), or rings **only when something is new** (see below). A run that could not start
  rings as a failure.
- **A list.** Most routines return one: tickets to review, pull requests waiting, failing tests.
  The result then carries `items` (`routine_result`, `docs/tools.md`), each with a stable `id`, a
  `title`, and optionally a `link`, a sentence, tags and a group, in the order the agent chose, and
  markdown beside them (`body`). The items are masked as every stored text, one line each with no
  control character and no invisible one (a bidirectional override, a zero-width space, U+2028),
  the summary too, and a link is a web address with no user name in it (`https://a.com@b.example/`
  is refused), shown as it is, with its host on the row, and never fetched.
  - **Compared with the last run, by id.** The last run is the routine's last **result** (a run
    that failed or was skipped gave none). An item whose id the last result did not list is **new**
    (the first result has no last: every item is new), and the ids the last result listed that
    this one does not are what **left**, said once, with this run: the run after it is compared
    with this one alone. A routine can ring **only when something is new** (`rings: new`): a result
    with no new item is kept in its history and rings nothing.
  - **The next run remembers.** The session of a run is given the last result's items, ids and
    titles, as data after every word of Flottille's (`<routine-last-items>`, which no title can
    close), the first 100 items and each title cut at 120 characters, so that the prompt can ask "what changed since yesterday".

## 6. Projects and workspaces

### 6.1 Projects

- `flottille project add <folder>` registers a folder. Repositories are detected: the folder
  itself if it is one, and folders one or two levels down holding a `.git`. The user confirms or
  edits the list.
- Per repository: base branch **rule** (an ordered list, first one that exists on the remote
  wins, default `[main]`; for example `[develop, main]`), remote (default `origin`), and its
  dependencies on other repositories of the project (used to order preparation steps and,
  later, merges).
- Per project: branch prefix, workspaces root (default
  `$XDG_DATA_HOME/flottille/workspaces/<project>`, or beside the project:
  `<parent>/<project>-work/`), which repositories a workspace takes by default (**all**, or a
  chosen set), variables, tasks, setup, skills, commands, "never" list, children cap.
- The project configuration is a TOML file Flottille owns (in its config folder), editable by
  hand and from the window. Nothing is written into the user's repositories.

### 6.2 Workspaces

Creation, the up-to-date base per repository (fetch of one branch into its tracking ref, with
freshness), `git worktree add`, preparation in the background with resume, failure capture and
the git invocation rules follow `reference/hemera.md` §6. Additions over that model, all required
by `reference/multi-repo-case.md`:

- **Repository set**: all of the project's repositories by default; the project can say so
  ("environment scope is not change scope").
- **No fetch imposed**: a repository with no remote, or whose fetch fails, starts from its own
  base branch, and the creation says so in one line (`docs/workspaces.md`).
- **Root entries**: when the project folder is not itself a repository, its other top-level
  entries (instruction files, shared folders) can be linked into the workspace folder by one
  setup step, never `.git` nor `.gitignore`.
- **Ordered per repository**: `run` steps can be declared once "for each repository, in
  dependency order" (leaves first), with `{repository}` in the template.
- **Variables replace shell hooks**: workspace variables (templated, for example
  `PACKAGE_STORE={workspace.path}/.store`, `COMPOSE_PROJECT_NAME=app-{workspace}`, a `PATH`
  prefix) are injected into every command run in the workspace and into the agent's command
  runs. No `.envrc`, no direnv.
- **Copy of ignored files**: `copy` steps take globs (`.env`, `.env.*`), per repository, never
  overwrite.
- **Removal** refuses a worktree with uncommitted files **or commits not on any remote**
  (`git log HEAD --not --remotes`), names them, and never forces. Commits no further than the one
  the forge says it merged are not lost, on the branch the worktree left too. Commits contained in another
  local branch of the repository (`git merge-base --is-ancestor`) are integrated, not lost: the
  removal goes on, and deletes the branch saying where it is (`it is integrated into dev`).

Agents are placed in a workspace or in the main checkout; what each may do there is the gate's
(§7).

## 7. The gate

Every tool call goes through one gate, as in `reference/hemera.md` §4: tool admitted for the
role, arguments decoded, place rules, then the call's **class**. The gate grants no right: it
says what kind of call it is, and the session's **mode** says who answers it.

- **Harmless** calls pass, in every mode: reading in the project, writing in a workspace, the
  commands the rules know to only read (those of `gh` and `glab`, and those of `acli` that only
  show or list: `docs/tools.md`, "`acli` in a run"), a task in a workspace. A known program is
  the system's only: named bare and found through the run's `PATH` outside the project, its
  workspaces, the place and the user's `~/.local/bin` and `~/bin`; an option that runs a program or reads past ignored files toward a secret takes it
  out of this class.
- **To judge** is everything else: writing in `main`, reading outside the project, a line the
  rules do not know or whose program is the agent's own file, an option of a reading program
  that runs one, a commit, a push, a forge write, a call of an API that writes (`web`), a change
  of the project an agent asks for.
- **Base** calls always come to the user in Ask and Auto, with a strong warning, and pass only in
  Full, the mode the user chose for that: a push forced
  (with a lease or not), rewriting history that is on a remote, discarding work in `main` or
  moving the branch it has checked out, removing git's reflog or unreachable objects, `.git`
  folders, git settings that run programs or lead pushes (`core`, `alias`, `remote`, `url`,
  `push`, `credential`, `include`, and every key whose value git runs, set by `-c` or `git
  config`, or through the environment), a push naming the program that receives it, running as
  another user (`sudo`, `doas`, `pkexec`), `acli`'s sign-in (`auth login`, `logout`, `switch`),
  sensitive places (`.env` files, credential folders,
  Flottille's own folders, another process's `/proc`), publishing, a merge whose checks are
  waived, a change of the project's tracker or of its rules, and the project's `never` list.
  They are looked for in every line a wrapper, an option or `git rebase --exec` runs, and in
  every end of a line whose program the gate does not know, so that no wrapper turns them into
  calls to judge.

Only a push the gate read and let through goes out: in Ask and Auto, every run's environment
rewrites push URLs to nowhere, but a run that is itself a `git push` the user or the judge allowed
(`docs/tools.md`, "Tasks and runs"). In Full a run has no such environment: a push from a script
is neither walled nor checked (the gate still reads a `git push` that is a line of its own).

What stays **refused** is not a permission but a call that cannot be made as it is: shell syntax,
a malformed call, a login printed, the daemon driven from a command.

### 7.1 The mode and the judge

Each session is in **Ask**, **Auto** or **Full**, a small three-choice control in the composer's
bar, the same in the composer that starts a session. A session the user starts starts in the
mode the user chose for new sessions on that machine (Settings, "New sessions", Mode, or
`flottille provider new-session --mode`; Auto until they choose, `new_session_mode` in
`providers.toml`, `provider.set_new_session_mode`), unless the user chose another mode in that
composer (or `flottille agent start --mode`), and the mode is the root's before its first message,
so that even the first turn's calls follow it. That composer shows the machine's default before
the first message, each time it is shown and after each start: a choice for one session never
carries over to the next. The default is the user's alone, for the sessions the user starts: a
session an agent starts, and a child, keep the rules below (a child follows its tree's mode, a
session an agent starts in another project is in Auto, never above its launcher's tree's; the
pilot door's `agent_start`, which an outside agent drives, starts in Auto; a launch from a tree on another machine takes that tree's mode,
Full included, as on one machine: [Machines are one](remote.md#machines-are-one)), so that a default of Full lends nothing to a tree that
is not in Full. Choosing Full as the default
says once, under the choice, what Full lends: a session's commands run as the user's, as in their
terminal: nothing is held back, the vault included (§7.2). A tree has one mode, its
root's, stored with the root and read at each call: a switch reaches every agent of the tree at
once, children included, those on another machine as soon as it is linked (#2262). Only the user changes it, in the window or with
`flottille agent mode <agent> ask|auto|full` (`agent.mode`, which switches the tree's root
whatever agent of it is named); no tool of an agent does, and a session an agent starts for the
user (`agent_launch` with `kind` `led` or `handed`) takes the mode of the tree that started it, Full included, never
above it: an agent in Full can already do what the session would do, the session caps still apply,
and the rules refused in every mode stay refused in it. Each tree keeps its own mode afterwards: a
switch of the launcher's tree does not reach it. It is kept when the session resumes. A session an
agent starts in another project (`agent_launch` with `project`) takes the mode that project gives a
new session, Auto, never above the caller's tree's: Ask stays Ask, and Full is never carried to
another project. An agent
reads its mode, never sets it: `session_read` with no `session` (its own id is not told to it)
answers with its id, its role and its tree's mode, and the text Flottille starts every session
with says so. Reading another session says the mode of that session's tree too.

- In **Ask**, a call to judge is a card for the user.
- In **Auto**, it goes to the **judge**, which allows it or asks the user: it cannot refuse, and
  base calls never reach it.
- In **Full**, nothing is asked: the agent acts as the user. Every call the gate would hold
  passes at once, base calls included (a forced push, inline interpreter code, a script the agent
  wrote), with no request and no judge, but for a workspace's removal that would lose work, which
  only the user discards (`docs/workspaces.md`, "Removal"), the first message of a session to another it did not start, whose leave only the user gives
  (§7.2), a tracker change that would send the worklog's token to another site or name
  another entry for it (`docs/tickets.md`, "Logging time"), a worklog deleted
  (`docs/tickets.md`, "Correcting a worklog"), and a change of About you (§8, "Instructions"),
  which every agent started after it reads. **A command it runs is the user's own, as in
  their terminal**: no namespace, no Landlock and the daemon's environment, as a command the user
  typed, so that the real `git`, `gh`, `bkt`, `acli` and `ssh` work there. **Nothing is held
  back from it**: their keys, SSH agent, display, sign-ins and keyring, and Flottille's own
  folders, its vault and the key that signs as this device (`docs/vault.md`, `docs/remote.md`).
  Flottille says so: in the mode's line, to the agent at the switch, and in the project's map.
  Leaving Full confines the next command again, and the agent is told; a command started in Full
  keeps what it started with (`docs/tools.md`, "In Full, a run is the user's own"). It is given
  its project's map at its start and again at the switch: its repositories with their folder,
  forge, remote, base branch and command line, its tracker and its place. Bare mode stays, the
  sandbox does not: the agent has only Flottille's tools, `run` stays its only way, and every
  refusal below stays a refusal of the gate, those that keep the user's logins and Flottille
  itself included. Each call it let through is recorded as
  allowed by Full mode (`gate` `full` in its `agent.tool_served` event and in the developer log),
  and its step in the session says "allowed by Full mode". The control draws Full in the alarm
  colour, so that it is never on by mistake. A request made before the switch stays the user's to
  answer. **Its limit:** code the agent runs (an interpreter's inline code, a script it wrote) acts
  with the user's rights, and the gate does not see what that code touches: in Full, no sandbox
  closes that. A hardened Full (a filtered bus, the vault encrypted at rest) is not built. The refusals below protect the user from an agent's direct or accidental use of
  what must never be touched; they are **not a sandbox**: a program the agent runs may still do
  any of it on its own. The same holds for a connection's server (`extensions.md`,
  "Connections"): the gate sees the action called and its arguments, never what the server then
  does with the user's rights, whatever the mode.

A call of a connection is **to judge** by default; the user may mark one action **passes**
(harmless) or **asked** (base: a card in Ask and Auto, never the judge's). The judge reads the
action's description as the user accepted it, in a block of its own, escaped, and never the
server's instructions. An action turned off, arguments that do not fit the accepted schema or a
limit, and a connection not ready are refused in every mode.

What becomes of a call, by what the gate says of it and the tree's mode:

| The gate says | Ask | Auto | Full |
|---|---|---|---|
| Harmless | passes | passes | passes |
| To judge | a card for the user | the judge allows it, else a card | passes, recorded as allowed by Full mode |
| Base (a forced push, a `.env`, a read of Flottille's own folders…) | a card, with a strong warning | a card, with a strong warning | passes, recorded as allowed by Full mode |
| Refused (a login's place, a write of Flottille's own folders or of a startup file, a launcher out of the tree, a git setting that runs later…) | refused | refused | refused |

**Refused**, in every mode, is a call that cannot be made as it is, or that bare mode does not
have: shell syntax (in a line, a task's or a setup step's line, a `git rebase --exec`), a
malformed call or an unknown action, a tool the agent does not have (a child's
`agent_launch` of a session, a child's `workspace`, a tool of its provider), a login printed (`gh
auth token`, `aws configure get`, `kubectl config view --raw`, `gcloud auth print-access-token`,
`git credential fill`, a password manager or a keyring: `pass`, `gopass`, `op`, `bw`, `rbw`, `security`,
`secret-tool`, `docker-credential-*`),
the daemon driven from a command (`flottille`), a brief, a title or a body longer than the judge
is given whole, a path that goes up out of a folder that is not there, a text the call does not take, a project write that cannot be done
as asked, the removal of a workspace another agent works in, and a call
of an agent that was replaced. It is also what would let an agent reach the user's logins, or
drive Flottille later or from outside its tree of processes, through a file tool or any path a
line names, every program a wrapper or a runner runs included:

- **a login's place**, read or written: `~/.ssh`, `~/.gnupg`, `~/.aws`, `~/.azure`,
  `~/.config/gcloud`, `~/.kube`, `~/.docker/config.json`, `~/.config/gh`, `~/.netrc`, `~/.npmrc`,
  `~/.pypirc`, `~/.git-credentials`, `~/.local/share/keyrings`, `~/Library/Keychains`,
  `~/.local/share/opencode`, wherever they are along a path, and `/etc/shadow`, `/etc/sudoers`,
  `/etc/sudoers.d`; Flottille's keys, the folder `remote/` of its state folder, in any case
  (`docs/remote.md`, "Identity and keys"), and its browsers' profiles, the folder `browsers/`
  beside it (`docs/vault.md`, "The runtime folder"); the agents' own folders of the home (`~/.claude`,
  `~/.claude.json` and its copies beside it, `~/.claude.json.backup`…, `~/.codex`), whole, where
  the path leads included (a link to them, a project that is the home folder); a file of a
  revision named `rev:path` (`git show HEAD:.claude/.credentials.json`, `git cat-file`, `git
  diff`) as the path it names; and the open files of any process, the agent's own command line
  and runs included (`/proc/<pid>/fd`, `map_files`, `/dev/fd/3`), which may be one. **A program
  that reads every file below a folder that holds one** of these places of the home, or the
  keys, is refused too, in any case (`grep -r`, `rg`, `diff -r`, `git grep --no-index`, `git
  diff --no-index`, `find` or `fd` that runs a program, `tar`, `cp -r`, `rsync`, `zip -r`), the
  folder named or the one it runs in (where `env -C`, `sudo -D` or git's `-C` move it), a
  search's pattern never taken for a folder: `rg -uu -a "" ~` would print `~/.ssh`. The home and
  every folder above it hold them all, so a recursive read of the home, of `~/.config` or
  `~/.local/share`, or of a project that is the home folder, is refused, naming the login's
  places it would read, and the agent searches the folder that holds what it wants instead. A
  project in the home (`~/code/app`) holds none: its own recursive reads are untouched. A listing
  (`ls`, `find`, `tree`, `fs_list`) is not refused, and `search` leaves the logins out. This rule
  keeps an agent from dumping a login by accident; it does not know every program and every
  spelling (a list of folders given through a file, a recursive program not named here), and
  code an agent runs in Full can read a login with a program of its own (`docs/remote.md`, "What
  this does not cover"). These refusals of paths are what keeps a login from an agent. The
  masking of outputs (a token key's value in a diff of a staged login file, `docs/tools.md`) is
  not a boundary: a line that reshapes the bytes (`xxd`,
  `od`, `base64`) gets them past it;
- **an agent's folder anywhere else** (`.claude`, `.claude.json`, `.codex`, and `.mcp.json`,
  whose servers Claude's command line starts once the user agrees, of a repository, a
  workspace, a copy in `~/Downloads`): it is a project's configuration, not a login, and is read
  as any file, but a `.credentials.json` or `auth.json` below it is a login's place, and **a
  write there** is refused: its settings and hooks run programs the next time the user opens
  that repository with the agent's own command line, outside the gate, so the agent asks the
  user to make the change. A line may write there without naming it (a patch applied, a branch
  checked out or merged, a stash popped, a folder copied, an archive unpacked): what an agent's
  run changed in the agent folders of its place is put back as it was once the run ends, and
  its result says it was refused, naming the files. Only the runs of a line the gate held (to
  judge or base, whoever let it through), the runs of a task and a workspace's setup lines,
  which run what its repositories hold, are guarded so (a setup line's put-back is told in the
  inbox, of no agent, and in its failure); a service, which runs in its own folder until it
  stops, is not. A line the gate let
  through at once only reads, or writes the files it names. Runs that overlap in a place, or in
  places one inside the other (a repository's folder in its project's), share one guard: the
  first notes the agent folders, a run in an outer place takes in what the inner ones noted,
  the last to end puts them back, and its result says so, as does an entry of the user's inbox
  (`run.agent_folders_put_back`), even when no run started. What the put-back removes or overwrites is moved to Flottille's state folder
  (`agent-folders/<run>`, dropped at the daemon's start once older than 30 days), which the
  result names: a user's own edit there during the run is
  undone, never lost. It writes nothing below a folder that is no longer a real one (a link
  made since, to the home or anywhere): that entry is said as not put back; each folder is
  opened by its handle, never through a link, so one made a link while the put-back goes on
  leads it nowhere. The agent folders right in the place and in each of its repositories are
  always looked at whole, wherever they are; the walk goes into no real folder named exactly
  `node_modules` (another case is walked, a link never followed), as the tool `search` does not:
  what a package publishes is not the repository's, and the gate still refuses a write there; the
  rest of a place of more than 500,000 entries is looked at up to
  that bound, and the result says its agent folders could not all be checked, as does an entry
  of the user's inbox (`run.agent_folders_unchecked`); so does a repository of the place whose
  folder is outside it (reached through a link), whose agent folders are not looked at. A run
  whose place's agent folders could not be noted is refused, with a sentence: nothing it wrote
  there would be put back. Past the bound on the contents kept (64 MiB), the settings files
  (`settings.json`, `settings.local.json`, `config.toml`, `.mcp.json`, `.claude.json`) and the
  scripts below `.claude/hooks/` are kept first, then the smallest; a file written between the
  look at the agent folders and the read of its content keeps none: it is not put back but moved
  to `agent-folders/<run>`, and the result says it changed while the agent folders were noted,
  not that the run wrote it. A run waits for
  the snapshot of its place, and for a put-back going on there, never for another place's. What this does not cover: a process that outlives its run (one that
  left the run's session, `setsid`), a long `serve` run until it ends, and a run going on when
  the daemon stops or crashes, whose place is not put back: a marker of each place guarded
  (`agent-folders/.guarded`) tells the user's inbox at the daemon's next start; the files also
  exist while the run goes on;
- **a write in or above Flottille's own folders** (its configuration, data, state and runtime:
  the store, `providers.toml`, `developer.toml`, the socket), or of Flottille's own program and
  the build staged beside it (`flottille.next/`, which the daemon's next start makes the program)
  and the folder a download is unpacked in before it is staged (`.flottille-update-*` beside the
  program); the program is the file at its path even once an update replaced it under the running
  daemon (`/proc/self/exe` then ends in ` (deleted)`). `~/.curlrc` and `$XDG_CONFIG_HOME/curlrc`
  are startup files: every `curl` of the user reads them (the update's reads none, `curl -q`).
  This covers the file tools and the literal command lines the gate reads; a command an agent
  runs is not confined by the system away from the program's folder.
  Reading them stays base: a card in Ask and Auto, allowed in Full, since what they hold has its
  secrets masked and the user may want an agent to read a log;
- **any write through a process's folder in `/proc`** that leads elsewhere (`/proc/<pid>/cwd`,
  `root`, `fd`, `exe`, `map_files`, `/dev/fd/3`): the daemon runs in `/`, so through it any path
  of the disk. Reading through `cwd`, `root` or `exe` stays base;
- **a write of a startup file**, or of a folder above one: `~/.bashrc`, `~/.bash_profile`,
  `~/.bash_login`, `~/.profile`, `~/.zshrc`, `~/.zshenv`, `~/.zprofile`, `~/.zlogin`,
  `~/.config/fish`, `~/.gitconfig`, `~/.config/git`, `~/.config/autostart`,
  `~/Library/LaunchAgents` (on macOS alone),
  `~/.config/systemd/user`, `~/.config/environment.d`, the desktop's `~/.config/hypr`,
  `~/.config/sway`, `~/.config/niri` (and the same under `XDG_CONFIG_HOME`),
  `~/.local/share/systemd/user` (and under `XDG_DATA_HOME`), and the user's programs,
  `~/.local/bin` and `~/bin`;
- **a git setting that runs a program later**, as the user: `git config --global` or `--system`
  (the user's and the system's own configuration), and in the repository's a key that runs a
  program or brings in a file (`core.hooksPath`, `core.fsmonitor`, `core.sshCommand`,
  `core.editor`, `core.pager`, any `alias.*`, `include.path`, `includeIf.*`, `credential.*`, a
  diff or merge driver, a filter, `protocol.allow`…). Removing such a key is not refused; where
  pushes go (`remote.*`, `url.*`, `push.*`) stays base. A program named to run for a remote,
  which may be this machine, is refused too: `--upload-pack`, `--receive-pack`, `--exec`,
  `git clone -u`, `git -c core.sshCommand`;
- **a program that opens a link on the desktop** (`xdg-open`, `open`, `start`): a run has no
  graphical session, so nothing would show. Refused where a launcher is, with a sentence that
  points to `web` `show_link`, which hands the user the link and lets the window open it after
  their click (`docs/tools.md`, "Showing a link");
- **a launcher** that starts what it runs outside the daemon's tree, later or on a host:
  `systemd-run`, `tmux`, `screen`, `zellij`, `dtach`, `abduco`, `setsid`, `at`, `batch`,
  `crontab`, `launchctl`, `osascript`, `dbus-send`, `gdbus`, `busctl`, `loginctl`, `systemctl` but for its reads (`status`,
  `show`, `cat`, `list-*`, `is-*`…), a desktop's or a terminal's remote control (`hyprctl`,
  `swaymsg`, `i3-msg`, `niri msg`, `kitty @`, `wezterm cli`; what drives the user's windows is
  refused in Ask and Auto and passes in Full, below), `ssh`, `scp`, `sftp` and `rsync`
  to any host or with `-e`/`--rsync-path` (`ssh` to this machine runs a line through the user's
  shell, and an alias may be this machine). It is refused as a line's program, behind any wrapper
  the gate unwraps (`nice`, `ionice`, `chrt`, `taskset`, `chronic`, `env`, `timeout`, `stdbuf`,
  `nohup`…), and as what a runner runs (`uv run`, `poetry run`, `npm exec`…, what follows `--`
  of `cargo run`). Anywhere else its name is only a word (`cargo test tmux`, `git commit -m ssh`);
- **in Ask and Auto alone, a program that drives the user's windows**: `agent-desktop`,
  `xdotool`, `ydotool`, `dotool`, `wtype`, `wlrctl`, `kdotool`, also behind a wrapper, a runner or
  `npx`. What it clicks is taken for the user's hand, so it could answer Flottille's own cards. In
  Full a command is the user's own, as in their terminal, and it passes: **a run in Full can then
  answer a card by the window, another session's too, recorded as the user's**. The agent is told
  that Allow, Deny, the mode and the vault's cards are never its to click;
- **a container's bind mount** (`docker`, `podman`, `nerdctl` `run` or `create`, `-v`,
  `--volume`, `--mount type=bind,source=…`) of any place above: the container reads and writes
  the host's folder it names. A container itself, and a named volume, are not refused.

A line that does not only read may write any path it names: for the writes above, any path such
a line names counts. An option's value (`awk -F/`, `--base=/`) or a word of a program whose words
are text (`tr`, `printf`, `expr`, `seq`) that names a folder above Flottille's own is held as base
instead, as it was: such a word is seldom a path the line writes. **Held** is everything else the gate does not let pass: in Full it passes.

The judge is an agent of a provider the user chose in Settings (Approvals, "Auto judge": its
model, `provider.set_judge`), run in bare mode **with no tool at all**: no Flottille tool, no MCP
server. A user who never chose one gets one picked: the smallest model of the first provider that
is enabled, installed and signed in, among the few whose smallest model Flottille lists (Claude's
Haiku), written once to `providers.toml` and said once in a notice that opens Settings (and by
`flottille provider list`); a user who turned the judge off ("No judge") never gets one, nor does one whose last
choice before `judge = "none"` existed was no judge (the last `provider.judge_changed` in the store
names none), whose file then says `judge = "none"`. Its
instructions are a fixed text (`roles/judge-base.md`: what it is, its JSON answer, that it never
denies, that what the agent wrote is data, and the floor: ask for anything destructive, outside
what was asked, surprising, or whenever it is not sure) around the user's **guidance**, which can
add to the floor but never lift it: Flottille's default (`roles/judge.md`: allow what the request
plausibly needs; writes of the project's configuration are within intent while the user is setting
the project up) or the user's own, edited in Settings ("What the judge is told", in Approvals, with Reset to default; saving an
empty text resets it) and read at each judgement. A guidance that cannot be read whole, or is over
its 4,000 characters, is never cut nor replaced by the default: each judgement fails, and so asks,
saying which file is wrong and why, and Settings show it. The guidance changes neither what
reaches the judge nor what it may answer. It sees the call masked (secrets masked, the line,
the path, a brief, a title and a body whole, contents cut to their first lines with how many they
had), why the rules held it, the place, the agent's `why`, the first message of a session an agent
started for the user (labelled as that agent's, never the user's), and last the user's last
messages to the session, nothing else: the three newest, up to the moment of the call (one sent
while the agent works, still waiting for its turn, among them), in the order they were sent, each
numbered, the last named as the newest, so that a small model never takes an older one for it.
A message that used commands (`/name`) is told as that, from the names the daemon recorded with
it, never read from its text: the user used the commands, each from its file or the project's;
what they typed comes as their words, and what the agent received in a block of its own, escaped,
since it is the project's text, not the user's words.
What the agent wrote comes in blocks of its own, every `<` escaped, so that no text of the agent
reads as the user's; only the user's messages say what is wanted. It answers one JSON object,
`{"verdict": "allow" | "ask", "reason": "…"}`. A failure, an answer that is not that object, or
30 seconds without one is an ask; a line or a path longer than the 8,000 characters it is given
whole asks without it, and the gate refuses a longer brief, title or body. A process of the provider is started for each judgement, and its whole
process group stopped after it. Each verdict is recorded with the
call (who judged, what, why: the `judgement` of its `agent.tool_served` event, and of its request
when it asks), shown on the card and in `flottille approvals`.
Without a judge, none picked or the judge turned off, Auto behaves as Ask, and the control carries a
small warning icon whose tooltip says so and whose click opens Settings, where the judge is
chosen. A judgement is a turn of the judge's model: it uses the user's quota on that provider,
which Settings say.

### 7.2 Requests

An "ask" writes a numbered request (the frozen call, its class, the reasons, the judge's verdict
when one was asked, the agent that asked) and is answered to the agent at once ("request #n is
waiting…"). A tool call never waits for a human or an agent. Who holds the request depends on
who asked:

- **A root's request is the user's.** It appears in the window, in `flottille approvals`, and in
  the event stream. The user allows it once or denies it: there is no lasting grant, but two,
  the leave below and an exception (§7.3).
  **The leave of a pair of sessions**: the first `session_send` of a session to another it did
  not start (nor was started by) is held for the user in every mode, Full included, and never
  reaches the judge; allowing it delivers the message and lets that session write to the other
  from then on, one way, each message then judged as a write is, until either session ends or
  the user withdraws it where the session's rights are shown (`docs/tools.md`, "Sessions that
  talk to each other"). Across projects the leave is asked even of a session the caller started,
  and the first read of another project's session it did not start asks it too: one leave, to
  read and write, per pair.
  **A launch in another project** (`agent_launch` with `project`) is held for the user the same
  way, in every mode, Full included, never judged, and every time.
  Ending a session that is not the agent's own child (`agent_stop`) is held for the user the same
  way, in every mode, Full included, and every time: nothing is kept (`docs/tools.md`, "Ending
  another session"). The one exception is a session the agent itself started as `led`, which it
  pilots: that one is its own to end, judged as any call in the tree's mode. A session the user
  opened, or a `handed` one, stays the user's.
  **A bot's scope is its leave** (`docs/bots.md`, "Its scope"): inside the projects it covers, a
  bot reads, writes to and ends every root session with no leave per pair, each call judged in
  its mode as a session's own (ending one it did not launch included, never held every time);
  a call naming a project or a session outside it is refused before anything is asked. The
  gate's requests stay the user's: a bot answers none.
- **A child's request is held by its parent**, as a `child-asks` delivery. The parent denies it or
  forwards it with one sentence of why (`approval_answer`); forwarding passes it to the parent's
  own parent, one level at a time, and from the root to the user, with every reason given on the
  way. **No agent can allow a request**: the gate's "ask" always ends with the judge or with the
  user, or with a refusal. A request held by an agent is not in `flottille approvals` and the user
  cannot answer it until it is forwarded.

An allowed request is re-checked and performed, and its result comes back to the agent that asked
as an `approval` delivery; a denied one comes back as a refusal with the why.

Agent-run commands get an environment without forge tokens, and without the repository's git
hooks (`reference/hemera.md` §3), and with every push walled but the run that is itself a
`git push` the gate let through: a push goes through the gate like any other call, and only so.

**Commands** are named instructions of the project (`commands.md`), sent to a session as `/name`:
a command grants nothing, each call the session makes goes through its mode like any other.

### 7.3 Exceptions

A rule can be right in general and wrong in one case: a check that refuses an old commit of a
branch, which the squashed commit does not hold, keeps a pull request from being merged, and the
base branch's protection keeps it from being merged past it. The agent stays blocked by default;
when it is, it may ask the user for an **exception**: it makes the very call the rule holds again
with `exception`, its reason, saying exactly what the rule refuses and why it is wrong here.

- The ask is a request of the user's in every mode, Full included, never the judge's, answered at
  once as any held call ("request #n is waiting"): no tool call waits for a human. Its card says
  the refused action exactly as Flottille read it, never in the agent's words alone: the call
  whole, the rule it lifts and what that lets the session do, the branch and the repository of a
  forced push, and for a merge the pull request (its number, branch, base and repository) and what
  blocks it, read on the forge when the card is made, with the protection bypassed. The agent's
  reason comes below, one line, then what else the gate says of the call. A child's ask goes to
  its parent first, as its other requests do. An ask on a call another machine answers is refused:
  exceptions are each machine's own for now. **Replaced by the rule (#1517)** ([Machines are one](remote.md#machines-are-one)): the
  call runs there through the code it runs through locally, its ask included. Kept until the code
  follows.
- Allowed, the call is done and the rule no longer stops **that session** until it ends (even to
  be resumed) or the user withdraws it, in the window (the session's rail, Exceptions, whose list
  stops at the rail's one height and scrolls inside, as Subscriptions does) or with
  `flottille exception withdraw`. Other sessions and the session's own sub-agents still ask for
  themselves. Denied or left unanswered, nothing changes. The exception and the answer stay in the
  session's history (`exception.granted`, `exception.withdrawn`). A session holds one exception
  of a rule: a second ask for it says on its card which one it replaces (`it replaces the
  exception for #12 of app/login`), and allowed, it does. It is granted once the call is still what
  the card said, for the call: one asked again since what it does changed says the whole ask again,
  the bypass included, and one not carried out leaves the session no exception but the one it held.
- An exception is what the user allowed, exactly that, nothing wider. It covers the branch and
  the repository it was asked for, and for a merge that pull request at the head commit and with
  the blockers its card said: after a `git switch`, a forced push of another branch, or the merge
  of another pull request, is held and refused as before, and a commit pushed or a blocker come
  since (a review asking for changes, another check failing) refuses the merge until it is asked
  again. `forge-state` has no scope, and its card says so. It lifts only its rule's reasons: what else the gate says of a call stays, and the
  session's mode decides it as before; one rule's exception never lifts another.

What can be asked for are the refusals that protect the project's own process, where the user
could do the same by hand on the forge:

- `force-push`: a forced push of the agent's own branch (`git push --force origin
  HEAD:refs/heads/<its branch>`, `--force-with-lease`, a `+` refspec), base and held by the
  project's never list; then judged as any push is. Only a plain line of `git push`, its forcing
  options, a named remote and one refspec whose destination is the workspace's branch named in
  full (`:refs/heads/<its branch>`, so that no `remote.<name>.push` setting sends it elsewhere),
  never `main`, `master`, `dev`, `develop`,
  `trunk`, `stable/*`, `next/*` or `release/*`, nor a base of the project's repositories, nor a
  branch the workspace resumed (it was the user's before), never a deletion;
- `merge-blocked`: a merge of the workspace's pull request whose required checks fail or whose
  branch protection blocks it (`forge merge`): that pull request merged past Flottille's refusal,
  with GitHub's protection bypassed (`gh pr merge --admin`, the rights of the user's own `gh`)
  only while something blocks it, and only at the head commit the card said
  (`--match-head-commit`); Bitbucket has no bypass, and its merge checks still answer. A merge
  nothing blocks needs none, and the ask is refused; so is one whose head commit the forge did
  not say, until it does;
- `forge-state`: closing, reopening or relabelling an issue or a pull request (`forge` and
  `tickets` `close`, `reopen`, `edit` of labels alone), then harmless. A close or a reopen with a
  comment is not one: the comment's text is judged as before, whatever the session holds.

What can never be asked for is refused with no ask, `exception` or not: a shell, or a command with
shell syntax; the value of a secret or of a credential, from the vault or from a file; anything
that leaves bare mode (a built-in tool of the agent, its own sub-agents, an MCP server other than
Flottille's); writing outside the workspace; rewriting the published history of a protected
branch; changing the gate's own settings or the agent's own permissions. So is an exception asked
for a call the gate lets through as it is.

## 8. Instructions

Built as in `reference/hemera.md` §7: a shared base, the role template, a cache boundary, the
per-session part, then the project layer, frozen per session. The base has three parts. **What
Flottille enforces** is fixed text that states what the gate does, so that an agent does not take
it for its own discipline. **About the user** is what the user says of themselves (`about.toml` in
the configuration folder, edited in the window's Settings, "About you"): their name, how to refer
to them and anything every agent should know, each optional; none set, no block. An agent reads
it and proposes a change of this machine's with `project {action: about | set_about}`, or of the
values of all machines with `set_about {all: true}`, which only the user allows, in every mode
(`tools.md`, "The project"). It comes before
the rules, in the part every project shares, so that every agent and every child has it, and what
a lead writes for another agent follows it; but a session a bot launched, which works for the bot
and does not address the user, is never given it (`bots.md`, "The sessions it launches").
**How to work** is the user's: a default text, the user's own for all projects, with a project's
own added after them (`projects.md`, "Rules"). The global rules sit in
the base, before the boundary, where every project shares them; a project's own sit just after the
per-session part,
since they would otherwise make the shared part differ from one project to the next. Alongside, the
MCP server's `instructions` explain Flottille itself to the agent (`tools.md`, "The server"). The project layer holds, per
repository and for the project folder: `CLAUDE.md` or `AGENTS.md` (the agent's own name first),
**and the local files `CLAUDE.local.md` / `AGENTS.local.md` when present** (they hold rules the
user keeps out of the repository).

After the per-session part, before the project layer, comes the list of the project's **skills** (texts an agent reads
with the tool `skill_read`: what knowledge skills hold in other tools): a name and one line each,
never the content (`skills.md`).

**The instructions and the tools are the same at every start of a conversation**, byte for byte,
until it is compacted or the user changes what they are made of (a role, a rule, a project's
forge): a process released after its idle minutes and started again resumes on the very system
prompt its cache holds. What varies from one start to the next is never in it but given in a
prompt: the digest of the memory (`memory.md`), a bot's notebook (`bots.md`, "Its notebook").

A project's **commands** (`commands.md`) are what slash commands hold in other tools, see
`reference/multi-repo-case.md`: `/name` sends a command's instructions, after a header that says
the workspace, its repositories by dependency level and the project's pull requests.

## 9. The built-in orchestration standard

`reference/orchestration.md` is today's manual way of running agents that hand work to each
other. Flottille turns it into the default behaviour: the lead's instructions carry its rules
(one precise task per child, lowest safe model, the brief's content, how to read a report, never
merge without the checks), and Flottille itself provides what was done by hand: the run folder
becomes the child's record, the report is a tool, waiting is deliveries, closing a child is
`agent_stop`, the caps are enforced.

## 10. The window

GPUI Fast with gpui-kit. What the user reads is in English, and will be in French too (#2641): each
sentence is whole in the file of its language, never in the code of a screen
(`reference/gpui.md`, "The sentences"). What an agent reads, the command line and the logs stay in
English. Screens of the milestone "The window":

- the head of the list at the left: the logo and the window's name, the **update's button**, New bot
  ("+"), then a search field; Settings, Machines and Services are one icon each at the list's foot
  (#2679). No bar is over the page, whatever the window's width: the list closes to its faces there
  (below, "The list closed"). The update's button (an arrow up,
  an icon button of the kit) is beside the name and **there only while there is something to
  say**: a build to download, downloading, ready to restart, waiting for no agent to run, a check
  that failed, or what is new and unread. Up to date with nothing unread there is no button at all
  (the version stays in Settings, General, Version). A dot of 8 px on its corner says the state:
  the run colour for a build available, ink for What's new unread, green when ready to restart,
  hollow when the restart waits for no agent to run, amber when the check failed; while a build
  downloads, a ring around the icon fills with the share received. Its tooltip says it in words
  (`0.4.5-beta.6 is available`, `Downloading 0.4.5-beta.6 · 41 %`, `Ready: restart to update`,
  `Updates once Flottille is idle`, `Could not check for an update`, `What's new in 0.4: since
  0.4.5-beta.3`, and `Flottille 0.4.5-beta.5 · up to date` for a button its open panel keeps). A
  click opens a **popover** under it (the kit's `Popover`; Escape, a click outside or the button
  again close it): `Flottille <version>` and `beta · <commit>`, the state's line, the action of
  the state (Download; the download's bar with the amount and Cancel; Restart to update, which asks
  first, always, in the one confirmation (Restart now, Restart when idle); Restart now while the restart waits; Check
  again), then `What's new in 0.4 · since <version>` (a dot while unread; it opens **What's new** and
  records it read) and `Version settings`. **What's new** is a dialog over the page it is asked
  from (the kit's modal, 640 px wide, as tall as the notes up to the window less the modal's
  margin): its title `What's new in 0.4`, under it `since <version> · this build <version> ·
  <channel> · <commit>`, a close button; its body scrolls (`docs/releases.md`, "What's new").
  Escape, a click outside and the close button close it, and the user is where they were, the
  focus on what had it; from Settings it stacks over Settings. It is no page and no place of the
  history. A failed check is said by the button and the panel,
  never by a toast. The button unfolds and fades in when something comes and folds away when
  nothing is left, what is beside it sliding over it; the dot scales and fades in and out
  and cross-fades between kinds; the popover rises and fades in, its state line cross-fades. The
  **What the user is told is kept by the daemon** (`docs/protocol.md`, `notifications.list`), so that
  a notification seen on one client is seen on every client and closing the window forgets nothing.
  A notification is a request that waits (`Request #3 waits for you`), a question (`Asks you a
  question`), a vault entry asked for, what a session did to a ticket or a pull request (opened,
  merged, edited or commented a pull request; created, edited, commented, closed or reopened a
  ticket, as `agent.tool_served` says a write of `forge` or `tickets` was done), a report, a
  failure, a pause, an outside service's incident and what the
  daemon says of a run's agent folders or a dropped message. **The window has no list of them**
  (#2625; `flottille notifications` and the phone list them): each is seen where it is.
  What waits for the user is on the row of its session (`NEEDS YOU`), of the session that leads it
  or of its bot, on its page, and rings (§11). Two places would hide it, and do not: a project or a bot
  hidden on this machine is back in the sidebar while something of it waits, and in the closed list
  the dot is on the bot's face, and on the button of the user's sessions, on every machine, whose
  tooltip counts them (`Your sessions · 2 need you`). A bot's message lights its row, a routine's result is counted on its
  tab and its project's row, a usage limit is in the sidebar's lines and on the rows that wait for
  it, a connection's state on its row in Settings. A pull request, a ticket and a pause are said by
  their session's row alone. **What no row and no page says is a toast that stays** until the user
  dismisses it or it is over: an outside service's incident (its button opens the status page), a
  forge's limit, a message dropped or a mode kept on another machine, what the daemon says of a run's
  agent folders (its click opens the session), a failure that is no session's (a workspace not
  removed, a folder kept). It is said once, silently, when the user is in the window and neither the
  quiet hours nor Do not disturb hold, and is then read; one more than a day old is not said.
  With several machines, the window follows each machine's notifications, a toast naming the machine
  (`docs/remote.md`, "What waits, and Ended, are every machine's"). An excerpt that is an
  agent's text (a bot's message, a report, a question, a routine's summary, what was posted to a
  pull request or a ticket) is plain text, its Markdown reduced to its words: never the raw `**` or
  backticks; a request's call is said as it is. A bot's
  message's toast is titled by the bot, and its click opens the bot's page; a routine's opens its
  result. A message a bot tells while its page is in front in a focused window, the user at it (§11), on
  whichever machine the bot runs, is read as it arrives, and rings nothing. Opening a
  session marks its notifications read; what arrives in the session that is open stays unread
  until the user opens it again or comes back to it (§11), the
  window being perhaps open with nobody looking. A request or a question answered anywhere (the
  window, the command line,
  an agent that holds it) is resolved, and so read. The daemon keeps 30 days, or 1,000,
  whichever is less, and what was read leaves once it is a day old, unless it still waits for an
  answer. What a session changes while its page is open is in sight, and rings
  nothing. Settings has a
  **Notifications** tab (the desktop's status, **Do not disturb**, a switch with "Until I turn it off",
  "For 1 hour" and "Until tomorrow" under it while it is off, and a line that says until when
  (`Until 14:30`), which cross-fades when it changes, then **What rings** with each kind's Ring / No ring /
  Off, its sound and, under it while it is heard, which one, **Sound** with its switch, its
  default sound (each kind's own, or one sound; the list is grouped and what is typed filters it) and its
  volume, **Quiet hours** with the range and the days), and a project's
  Settings a **Notifications** tab with each kind's level ("As Settings: …", the general level, or
  Ring, No ring, Off) for that project only;
  the search field, "Search  Ctrl K", is a **quick switcher**: Ctrl K anywhere in the window or a
  click on the field opens it over the page (the modal layer, near the top), its own text field
  focused; Escape, a click outside, the mouse's back button or choosing a result closes it, and
  the focus goes back to what had it. It finds, in groups with their headings, **Bots** (by name, by
  the first words of their role and by the projects they work in, those of every machine alike; each
  with its picture, its projects, and, on another machine, `on server` and that machine's mark; it
  opens the bot's page, and a bot is never listed as a session), **Sessions** (by title; each with
  whose it is, `You` or the bot that launched it, whose face leads it, its project and its
  workspace, then its state as the tree shows it, else how long ago), **Projects** (a project with
  its picture and its folder, and each of its workspaces, which open the project's page),
  **Settings** (the subjects of the settings and their lines, by the names and the other words
  `settings/subjects/` gives them, never a list of the switcher's own; each project's settings and
  each bot's) and **Actions** (New session, Add a project, New bot, Services, What's new: one list in
  code, `actions()` of the switcher, where a new screen adds its entry). A setting found opens the
  settings where it is; once they are a page, its line lights up. It
  matches each word typed, ignoring case, accents and ligatures, in the title (its letters in
  order, close together, are enough) or as a whole in the words around it (what is said at the right
  of the line), a name typed whole first whatever its group, then the best match,
  and the most recently active among equal ones, and marks what matched; the best
  match of all groups is the chosen one.
  With nothing typed it lists the bots, the one whose page was opened last first (one this machine
  hides only once its page was opened), the recent sessions, the projects, the subjects of the
  settings and the actions. While it is open, a read of
  the daemon changes what the results say (a state, how long ago) but not their order: nothing
  moves under the pointer until something is typed. The arrows go from line to line, from the last
  to the first too, Enter
  chooses, and the pointer, once it moves, marks the row it is on and a click chooses it. The chosen line has one
  light for the whole list, which slides from line to line over `HOVER`, from where it is when the
  keys go faster than it does, and is there at once when what is typed lists others; its face is the
  only one that lives. Ctrl K waits while
  a dialog or a list is open. It searches what the window already holds from the daemon (the
  tree, the bots, the projects), never the content of conversations (that needs an index);
- left: the list, 272 px wide (236 px under 1,240 px): **the bots** (`docs/bots.md`, "In the
  window"), **Your sessions**, then **Projects**, each of the two under a heading that says how many
  it holds, folds it with a click (its chevron turns, its rows fold away over `PANEL`) and ends with
  its "+" (New session, Add a project); what is folded is kept by the daemon with the sidebar's state
  (`sessions_open`, `projects_open`). Two lines are always 2 px apart (`design::list::BETWEEN`). When
  the list has no room for everything, the sessions alone give way, down to a third of the window's
  height, and scroll within: the projects stay in sight; past that the whole list scrolls.
  **The list closed** (#2680): its edge (a line comes under the pointer) or `Ctrl B` closes it to
  76 px and opens it, which the daemon keeps (`list-closed`); an open dialog or list keeps the key.
  Under 760 px it closes by itself, with no edge, and opens again with the room. It keeps the bots'
  faces, in their column, with the orange dot of what waits, the ink dot of what is new and the ring
  of a machine that is off on the corner of each; under the logo the update's button, New bot and the
  search's icon, one under the other; and one button for each of the rest: the **usage limits**
  several wait on (while there are some), **Your sessions** (one dot for them all: orange when one
  waits, ink when one has something new, blue when one works, its tooltip counting them) and
  **Projects** (four tiles, the pictures of the first four). Each opens beside it, in a panel, what the
  open list has under its heading, whole: the ended sessions, the "⋯" of the projects, the "+" as its
  last line, every row's menu. A page one goes to or a dialog one asks for closes the panel. Settings,
  Machines and Services are one under the other at its foot. Each line says its name in a tooltip and
  to a screen reader. The width moves over `PANEL`; as it closes, the words fade over `HOVER` where
  they are, never cut nor sent to the line, then the buttons come (after `PRESS`, over `MODAL`), and
  the other way as it opens (`slide.rs`, one entity each part of the list reads).
  **Your sessions** are the user's own (below), of every project, **in one flat list**, those of every
  machine of the user together; one a bot launched is a line of its bot's page and none here, until
  its bot is removed. A row is its title alone, 34 px high, until it has more to say: a workspace,
  what it waits for, the sessions it leads, its pull request, a browser or its machine is on a second
  line, after the name of its project, which unfolds and folds away with what it says; the time at the
  row's end says the project and the place in its tooltip.
  A session of another machine carries that machine's mark alone on
  its second line, never its name: its icon in its colour and the badge of its state, saying
  `server · online` or `server · offline since 22:14` when hovered and in its label, the row
  greyed while it is off, `docs/remote.md`, "One list of every machine"; every page works on any of those machines, Settings and
  Add project choosing which, without anything else switching: the list stays this machine's, each
  machine has its own connections, kept open, and a page of another machine reads that machine
  only, `docs/remote.md`, "Built (#1271)". **A project's row** is its picture, made from its name
  (`docs/projects.md`, "Its picture"), its name, and a dot only while one of the user's own sessions
  there waits for them: what a bot's session waits for is on its bot. It holds no session and folds
  nothing; it is the chosen row while its page is open. **Each project row says where it lives**: with
  another machine paired, a mark after its name for every machine that has it (the last
  thing of the row, at its right edge, after the row's own mark of what it holds, which unfolds and
  folds away to their left: the machine icons stay in one column down the list, #1697), the machine's icon in its colour (`docs/remote.md`, "A device's card"), side by side, this machine's
  included; hovering a mark says `server · online`, `server · offline since 14:02` or `pc · this
  machine`. **A machine's mark** is one component of the kit (`MachineMark`), drawn at three
  sizes (a group's heading 16 px, a project's row 14 px, a session's second line 12 px): the
  icon keeps the machine's colour, its identity, and a small badge on its corner says its state
  by a **shape**, never by the machine's colour: a house for this machine, a filled green dot
  online, a hollow ring offline (the icon greyed), an amber dot with an up arrow when it needs an
  update, a dashed ring when this machine cannot say (#1249). A state that changes fades and
  scales the badge over `PANEL`. The words are in the mark's tooltip and label only.
  **A project several machines have is one row**: two projects are the same when the
  remotes of their repositories are the same (normalised: scheme, user, port, `.git` and the
  case of the host do not count; a project of several repositories matches when all of them
  match), whatever their names; a repository with no remote matches none. Two projects of one
  name but other repositories stay two rows, the second saying its machine in small at the end
  of its row. A project that only machines that are off have is greyed and says `offline since
  14:02` under its row, its ink fading as the machine goes and comes back. The Projects header's
  "⋯" holds **Group by machine**, a switch (off, with "One machine" as its reason, until there is
  another machine; the menu is built once, so a machine that comes or goes never closes it): the list
  becomes one foldable section per machine that runs agents (its mark and its name, the heading
  ending with no words; a phone or a viewer, which holds no project, is no section), each with the
  projects that machine has, a project several machines have under each
  of them, none repeating the mark of the section it is in, the user's sessions being gathered under
  the machine each runs on, as the bots are; switched off, the one list comes back, and the rows move
  between the two over the sidebar's motion. The choice and each section's fold are kept by the
  daemon with the sidebar's folds (`window.get`, `sidebar`: `by_machine`, `machines`,
  `on_machines`), so every window of the machine shows the same arrangement. **The list is the
  user's to arrange** (#1229): a project row is dragged to its place (the row lifts and follows
  the pointer over a dashed slot, the rows around slide aside, the dropped row settles; Escape, or
  a drop beside the list, puts everything back). The Projects header's "⋯" (always there) holds
  **New group…**, a dialog with one field: a group is a foldable heading, a light divider (#1535):
  its chevron, its name as typed, a rule that fills the row, and its count at the right end; its
  ink goes to the text colour under the pointer. It is made at the end of the groups and
  unfolded, which comes before the projects outside any group. Projects are dragged into it (onto
  its heading: first place) and out of it, and groups are dragged among themselves by their
  heading; its projects sit at the indent of the others, the divider saying where the group
  starts. A folded group says nothing of its rows but its count and, in a slot of its own before
  the count, the dot of its projects when one has it, which fades in
  as the group folds and fades out as it opens or as the mark goes, never moving the name. Each
  heading has a menu of its own, opened with a right click on it (#1536): **Rename…**,
  the New group dialog holding the group's name (its own name, in another case, is its to take;
  another group's is refused as when making one), and **Remove**, which sends its projects back to
  the list, at the end, none removed: no dialog asks: a toast says it with **Undo**, which puts the group
  back at its place with the projects no other group took since. The heading folds away
  with its gap, its menu and mark as they were drawn last. A group that is made unfolds
  and fades in, with its space; the rows that go into it from the list slide there, and when the
  stored arrangement reaches a window after its first rows they slide into their groups rather
  than jump. A project that is new, or newly seen on a machine, is at the end of the list, outside
  any group, and unfolds there. **A project can be hidden on one machine** (#1526): each project
  row has a menu of its own (a right click), with **Hide on this machine**; the row folds away
  with its sessions and its gap, a toast says it with **Undo**, and it unfolds again when it is
  shown. It is the user's view of
  this machine alone, kept by this machine's daemon (`project.hide`, `project.hidden`,
  `docs/protocol.md`), so it hides nothing on another machine's window, sends nothing to the
  machine that has the project, and leaves the project and its sessions as they are. It works on
  any project of the list, this machine's own included: no rule of its own for another machine
  ([Machines are one](remote.md#machines-are-one)). If its page is the one in front, the next
  shown project's page opens (none when none is shown), as after a removal; a machine whose
  projects are all hidden leaves the sections of Group by machine. A hidden project is no longer offered where
  a project is chosen (the quick switcher's Projects, a vault entry's project, a task's copy),
  but its sessions are still found by the switcher, and **while a session of it needs the user, it is
  back in the sidebar, and rings as it would**: hiding hides the project from view,
  never a question waiting for the user. A bot is hidden the same way, from its row's menu or its
  page's "⋯" (`docs/bots.md`, #2101). Settings, General, has **Hidden** (this machine
  only): one list of the one pattern for the projects and the bots, each row with a **Show** that
  brings the project or the bot back, its row unfolding in the sidebar. `flottille project hide|unhide <name>` and
  `project list --hidden` are the same methods. The order and the groups are the user's, so they are kept by the
  daemon under their own key (`arrangement`: `order`, `groups`, `docs/protocol.md`), apart from the
  sidebar's folds so that one window's fold never erases another's groups, read by a window when
  it opens and again at each change it makes (applied to what the daemon holds, so that a window
  that was open before another made a group does not erase it, but two windows changing it at the
  very same instant can still lose one of the two changes: the daemon reads, then writes), never
  in a project; a project is
  dragged from its own row; New group… is not offered while the projects are shown by machine
  (the entry says "Shown by machine"), and a project that a machine does not give for now keeps its
  place and group for when it is back; Group by machine shows the sections instead of
  them (the list folds away and fades) and switched off they come back as they were. Sessions are sorted by
  last exchange (the later of the last message the user gave it and the end of its root's last
  turn, its creation before either: the session that last had one on top. Work done during a turn
  never moves a row, so two sessions working at once keep their places; a state is drawn by the
  row's mark, never by reordering: no state moves a row, and a root blocked by someone else keeps
  its place, below, #1694; the order stays by last exchange, so a session whose turn ends rises). There is no row for `main` nor for a workspace: workspaces live on the project
  page, and one with no session is not in the sidebar. A session is titled by the title its agent
  gives it in its first turn (`session_title`, 3 to 8 words, `docs/tools.md`, "The session's
  title") or the user gives it (`Rename…` in its row's "⋯" menu and its header, a dialog with a
  labelled field; the user's title always wins), a session an agent of another machine or an
  extension launched by that launch's title (not one an agent of this machine launched, nor one
  detached from it since), and until then by the first line of
  its first message that says what the work is (a greeting or a single word does not: the session
  is `agent <id>` until a later message of the user does); a new title fades in over the old one in
  the row and the header; a session an agent started says it in
  its page's header, "started by <agent>", not in the sidebar. **The sidebar holds the user's
  sessions only** (#1537, [Machines are one](remote.md#machines-are-one), points 6 to 8): those
  the user starts, on any machine, with the machine's mark, and those an agent handed to the user.
  A session an agent launched, led or a child, on this machine or another, belongs to its launcher
  and is a row of its launcher's Agents panel, never of the sidebar: no indented row, no
  connector, no pilot's chevron. A launcher's row carries the most urgent mark of its whole
  launched tree, at any depth and on any machine (a launch that needs the user, else one that
  runs), its tooltip naming that launch (`Needs you: a permission of bench`); "Ended" at the
  sidebar's foot holds the user's sessions only. A session handed to the user (detached from its
  lead) leaves its launcher's panel and arrives in its project's rows.
  **A pilot sums up** what it leads, while it leads at least one live session: its first line
  keeps its own title, and its second line is its place then the summary, `main · 4 child sessions · 1
  needs you · 1 red check · 1 blocked by Maya`, each part in the ink of what it says, in place of
  what it waits for (still said in the line's tooltip). The words are one function of
  `flottille-core` (`leads::summary`) over the lines of its tree, so that every client says the
  same: the count of the live sessions it leads; those that ask something of the user (every
  request its pilot hears, #1305: a question, a vault entry, a call held, a connection), its own
  launches of a led session held for the user's approval counted there too; those whose pull
  request's checks ended red or the last run they followed ended red (`run` of the tree's line,
  #1494), each counted once; those blocked by someone else, with who (`blocked` of the tree's
  line, #1451). It counts the sessions its Agents list, wherever their rows sit (another machine's
  group included), a child its tree launched on another machine not being one it leads; a red
  check is the pull request or the run its tree's line says, never one a page of this window
  happened to read. The summary alone says a red check: no led row among the Agents says one,
  of this machine or another, its mark and line 2 saying its state (the maintainer's choice,
  #1494, confirming #1630). A part with a zero is not said. A pilot that
  leads nothing has no summary and its row says what it is about, as any session's. The summary
  unfolds and fades in after the place when it first leads a session, its words fade as they
  change, and it folds away once it leads none.
  **The Agents panel of a session** (#1537) is one list of everything it launched: one-shot
  children, reviews and lasting launched sessions, of this machine and of others, in one tree
  (`agent.tree` holds the sessions an agent of the tree leads as that agent's children). **One row
  shape**: a state mark, then the name on one line; line 2 says what it is doing, its model and
  effort then what it does for a one-shot, its place then what it does for a lasting launch, `asks:
  <question>` while it waits on its launcher; a machine's mark when it is not this machine (a
  launch's row, its machine's icon and name, drawn at the same place, as before). A row that holds
  agents of its own (a review's checks, a launch's own launches) has a chevron at its right: they
  fold under it at any depth. **The panel shows one level** (#1804): every such row is folded until
  the user unfolds it, one that gains agents while shown too, and what the user chose holds for
  that row while the window is open, whatever page is shown meanwhile and however the tree changes
  (a review that ends stays as it was left); the chevron turns and what is under it folds or
  unfolds over `PANEL`. Its line 2 says how many agents it holds after what it says, `main · 3
  agents`, its words fading as they change, and a folded row's mark is the most urgent of what it
  hides, so that nothing that needs the user is hidden. A review is a row as the others, `3/4
  checks · 2 findings` on line 2 (which counts its agents already), its checks under its chevron. **No ended agents
  in the panel**: an agent that ended (reported, stopped, closed by its launcher) folds its row away
  and leaves; there is no "N ended" row, the conversation says what it reported. The list scrolls
  within about half the window's height, so that it never pushes the sections under it out of
  sight. A launch arriving unfolds its row; a mark that changes cross-fades. A launch held for the
  user has no row until it starts: it is asked above the field, as any request. **Opening an
  agent from the panel** shows its conversation in the page, the panel staying and its launcher in
  view: the header says "launched by <launcher>", a link that opens the launcher, and in place of the
  composer a bar says "Launched by <launcher>, which talks to it. You can answer its questions or
  stop it.", with **Stop** (secondary, disabled with its reason once it ended; it stops the agent on
  its own machine, its launcher hearing of it) and **Back**, no input. A session launched to last
  (a led session) is the user's to write to as well (#1696): its bar says "Launched by <launcher>,
  which talks to it. You can write to it, answer its questions or stop it.", and under it the note
  of a led session's page ("Your messages go straight to this session; its parent is not asked.")
  and its own composer unfold, folding away when the page shows another agent. What it asks the
  user (a call held, a connection, a vault entry, a write access) is a line of its conversation and
  a card above the page's field, named with it and answered there, as any request; the
  launcher's own conversation does not take that line, and the launcher's row in the sidebar says
  it needs the user. An agent of another machine
  than the page's (a launch there, or a session a pilot of another machine leads here) opens the
  same way, in its launcher's page: its conversation is read on its machine, its ghost first, as
  that machine's page would read it, and Stop goes there (#1537, `docs/remote.md`, "Machines are
  one"); its requests are read there too, for as long as its launcher's page is open:
  the stack above the page's field holds them beside its own tree's, each card told by its machine and its number
  there (two machines' numbers never mix) and answered on its machine, as a local launch's is
  (#1696); a connection it proposes opens its dialog on its machine. A request of it for a vault
  entry waits there the same way, told by its machine and its number there: Dismiss and Accept
  go to its machine, and New entry and Edit open that machine's vault form, whose secret is kept
  there (#1706, `docs/vault.md`). A question it asks its
  launcher is its card with its answers, the user able to answer it too (`agent.answer`), the bar
  adding "Its launcher answers at the end of its turn; you can answer here too." A led session's page header says "reports to <parent>", and a line above its composer says
  "Your messages go straight to this session; its parent is not asked." (it names no session: a
  sentence of the window that quotes a session's title shows it on one line at most, cut with an
  ellipsis, in emphasis, never wrapped into the sentence). The row's menu of a
  session an agent started offers "Keep it for me" (`agent.detach`, a toast says the
  result; the lead's title is a second, fainter line of the entry, cut to one line, never wrapped; the
  agent's menu in the session's rail offers the same action while the session is led): the row slides back among the project's sessions, its indent and mark fade, and the
  header's line and the note fold away. A led session's row says what it runs on, its model and its effort by name (`Sonnet 5.5 · medium`), after its place on its second line, its words fading in as they change (a model or an effort the user or its pilot changed). A question a led session asks its pilot shows in its
  conversation as a card, "<session> asks its parent <parent>", with no answer box and, under it in
  small text, "Its pilot answers at the end of its turn; you can answer here too." (the user's
  messages reach the session, as the note above its composer says). The last one still waiting
  stays in sight under the steps while the session waits on its pilot; once the pilot no longer
  follows the session, the card folds away and the question comes again as the user's own, "<session>
  asks you", with its answer box. Each session takes
  **two lines**:
  the first is **what it is about** (below), else its title, and, at the right, **one mark**,
  chosen in this order: its state
  (running, needs the user, waiting) when it has one, else a small dot when something new was
  written in it since it was last opened (an agent's message, a report, a delivery that woke it, a
  ticket or a pull request an agent changed), else how long ago it was active; and no text badge.
  The second line, faint, is the place it works in (a folder icon and `main` for the project
  folder, a branch icon and the workspace's name) and then, when there is room, its pull request
  `#123` with its checks' mark (a check, a cross or a dot: shape as well as colour); it is cut
  with an ellipsis inside the row and the whole is in a tooltip. While the session waits, the line
  says, right after the place, what it waits for in a few words (`main · waits for checks of
  #812`, `waits for <title of the session it leads>` (its title as it is now, renamed or not;
  in the tooltip only while its summary takes the line, above),
  `wakes at 10:42`, `resumes Sun 27 Dec, 13:00`, `paused, resumes when you write` for a following
  paused because the two sessions wrote to each other alone, the same facts as the mark's
  tooltip): cut with an ellipsis inside the row, the whole in the line's tooltip, unfolding and
  fading in when the wait begins, fading from the old words to the new when they change, and
  folding away when it ends, with the row's height unchanged. The pull request is the one the
  daemon gives with what the session is about (below), found among the items it keeps by its
  branch, so a workspace whose project page was never opened shows it too; else the one the
  project page last read for that workspace (`workspace.forge`). The sidebar asks the forge for
  none, and the pull request fades in when it becomes known.
  **What a session is about** is derived by the daemon, never asked of the forge nor of the
  agent: titles drift (given in the first turn, they no longer say what a session works on once
  it moved to the next ticket), what it took in hand does not. The latest ticket it took in hand
  wins: its workspace's linked ticket, then one it changed (`tickets` `comment`, `edit`, `close`,
  `reopen`, `status`, `log_time`) or subscribed to; a pull request it opened (`forge create`) is
  the subject when it holds no ticket, and beside the ticket when it does; a ticket it only read
  (`tickets show`) counts only while nothing it holds is open, and a search never moves it. Once
  all it held is closed or merged it is free: `Free · nothing in hand`, in faint ink, its page
  saying what it last held (`#5 done · #12 merged`). An ended session keeps the subject it had
  when it ended. A session that never held anything has no subject and shows
  its title. The row's first line says its title across the row's width (the ticket's title, else `#12` and
  the pull request's title, else `Free · nothing in hand`); the session's own title stays in the
  line's tooltip. A title its agent gives with `session_title` in a later turn the user started
  answers them and is theirs, as Rename… sets it (#1788): it wins the first line and the header
  at once, with the motion of a rename, on any machine. The page's header says the row's first line, by the same rule, at once when the
  row is clicked: the ticket's or the pull request's title, unless the user renamed it or it leads
  others; a free session's header says its own title rather than `Free · nothing in hand`. Rename…
  opens holding those words, and saving them unchanged names nothing. The ticket's key is never on the first line, where it
  would push the title: it is the mono word of the second line, before the place, in place of the
  model a led session runs on (a session about no ticket keeps its model there). A title the user
  gave (Rename…) wins the first line the same way. The session's page says it in the **Workspace** section of
  its right panel, never in its header (title and place only): one line under the workspace's own
  ticket line, the key (`SHOP-60`, `#12`), its title, and an icon button `Open <key>` that opens
  its page on the tracker or the forge, its tooltip saying `What it is about, from <where it comes
  from>.` (`the workspace's linked ticket`, `a ticket it changed`, `a pull request it opened`…),
  so that a wrong guess can be understood; and, under it, what a free session last held, in faint
  ink (`#5 done · #12 merged`). A line the section already says is not said twice: the ticket the
  workspace links (its keys compared whatever their spelling: `#5`, `5`, `abc-1`, `ABC-1`) and a
  pull request that has its own line there. A page with no workspace says them all the same; its
  runs stay in the rail. A subject that changes fades in over
  the old one, the key unfolds and fades in on the second line as the model fades out, and back, and
  the row's height never changes, nor does anything on its first line. The mark says its words under the pointer
  (`Needs you: a permission`, `Waiting: checks of #1`, `Running`, `New since you looked: opened a
  pull request`); the dot is cleared when the session is opened and lives as long as the window.
  A state is drawn by its shape as well as its colour: a spinner for running, a pulsing dot for
  waits for the user (it pulses for three cycles, 5.4 s, while the wait is new, then rests as a
  still dot: a page that waits for the user draws no frame at rest), a **clock** in the palette's
  `pend` colour for waiting (between turns for
  something outside: a pull request's checks or a review, a session it leads, a wake, its quota's
  reset), and the quiet ring, in the faint grey, only for rest (idle, denied, stopped). `pend`
  is a violet of its own in both themes, neither the orange of "needs you" nor the blue of
  running nor the grey of rest, and reads on every surface like the other state inks (contrast
  checked by the kit, the way the palette's other inks are). The same mark and colour are
  drawn in the rail's tree of agents, on the project page's Work tab and in the session's header,
  whose `WAITING` pill takes the colour.
  The mark is where the work is, once: on the session's own row while that row is in sight, and on
  a folded project, which shows the strongest mark of what it holds, only while it is folded
  (never on a row and on its project together); a session whose agent ended shows no mark. A
  session that becomes the latest active slides up to the top; the one that is open stays open,
  whatever moves around it. A click on a project's name opens its page and leaves its sessions as
  they were, only its chevron folds and unfolds them; a session's row offers a menu with End
  session (the confirmation of the session page, counting the agents that end) and, on an ended
  session whose agent can resume, Resume, with no need to open the session first. A session is
  started in a place from the project page (each place's "New session here");
- a project's page as its work (#2711, [`projects.md`](projects.md), "Its work"): its picture, its name and
  its folder, New session and its settings; then what waits for the user, what is under way, what is to do
  (the first five) and what was done lately, a piece a line, and at the side who works here and what comes.
  A piece opens in the panel a session opens in over its bot's page, with the card of what waits for an
  answer. It reaches the user with everything it leads to (#2712); until then a project's page is this:
- a project page: a header with its name, its folder (relative to `~`), Settings and New workspace
  (its two buttons), and a chip per repository with the branch its checkout is on (none for a
  project of one repository); under it **New session**, which opens **the dialog that starts a
  session** (#2698), over the page shown and moving nothing behind it. The same dialog opens from
  every place that starts one: the list's "+", open or closed to its faces, Ctrl K, a place's "New
  session here". It asks, one under the other: **What do you want done?** (pictures, files and large
  pasted texts are taken as a session's composer does, and go with the first message); **Where**, a
  line for each project shown (its picture, its name, its folder and how many repositories it holds;
  past five, the list scrolls), **New project** under them, and **Works in**, the place in the project
  chosen, whose menu ends with New workspace… (a branch, its base, a ticket, its setup); **Runs on**,
  the machine, while several have the project; **Model**, with its effort and its account; **What it
  may do alone**, the mode. With no provider ready it says "No provider is ready. **Open Settings**",
  which opens Agents, Providers. Enter in the field or **Start** starts it. Another project or
  another machine chosen takes what is written, the model and the mode chosen with it. Closed (its
  cross, Escape, a click outside), it keeps what is written: asked again from the list or Ctrl K it
  opens where that is, else on the project of the page shown, else on the first one. The moment the
  first message is sent, it closes and the session's page opens, with its place, the message and a skeleton of the answer under
  it, standing in for the session until Flottille answers; the session started then takes that
  page's place, the same page, and the stand-in fades out once the conversation shows the
  message. A start refused says why there (and in a toast), the message kept in the dialog,
  with Try again and Edit message, which opens it again. No page change shows "No project yet." while projects are
  listed: a page not known yet is a skeleton (#1579); then its tabs, **Work**, **Pull
  requests** and **Tickets**, **Progress** while
  the project declares a tracker (the fourth), and **Routines** in every project, after Progress,
  then **Memory** while it is on and **Done**, the last, what was done in the project between two
  days ([`done.md`](done.md), "In the window"),
  the chosen one alone below them (`reference/gpui.md`, rule 13). **Progress** is a project's
  milestones and their tickets (`tickets.md`, "Progress"), read when the tab opens. **Routines**
  (§5.10) lists the project's routines, each with its trigger, its mode and its last run, and a
  dot while its last result with something to say is not opened; the tab's label counts the
  results not opened (hidden at zero). A routine opens its page in the tab (`Routines / Tickets to
  review`): its trigger, mode, agent, who made it and who edited it last when an agent did
  (`Made by`, `Edited by` and the session's title, each unfolding when it comes) and prompt, **Run now**, **Pause** or **Resume**, **Edit**,
  **Remove…** and its history, each run a session, ended ones too. A run's **result** page,
  opened from the tab, the history or a notification, shows its report as a reply is drawn (the
  markdown the result gave beside its items, else its summary), then its **items** as the kit's
  rows, in the agent's order: the title (the row opens its link with the system's handler), the
  sentence under it, the tags as chips, `New` first on an item new since the last run, under the
  heading of their group; at the foot what left (`Left since the last run: ABC-377`), with
  **Open the session** (read only once it ended); a skipped run has no session and says so; a
  run whose work goes on shows, read live, only what Flottille knows of its session (its state,
  its branch, its pull request with its checks, the requests that wait, the agent's last
  message). A routine is made and edited in the kit's dialog, from its project's tab and in it
  (the title says the project, `New routine in app`; no field moves a routine to another
  project, which `routine edit --project` does for scripts): name, prompt; the agent, model and
  effort side by side; the trigger (a schedule, or an event and the fields of its kind), with
  one line under it that says what it gives as it is typed (`Runs every weekday at 08:00
  (Europe/Paris) · next: Mon 14 Dec 08:00`, the next run read by the daemon's own schedule code;
  `Runs when nightly.yml fails on dev, not before 08:00, at most once a day`; or why a value
  is none); the mode, each with its line; and where the result rings (when it has something to
  say, only when an item is new, never). A project without a routine says what one is and
  offers **New routine**. **A run is
  no row of the sidebar** (#1893): it lives in this tab (its history, its result page, and from
  there **Open the session**), and the quick switcher and the "Ended" group leave it out too. The
  sidebar says nothing of a project's routines (#2111): they are reached from the project's home,
  this tab, which counts its results not opened. The phone's first page still says a project's
  rows with what its routines hold, `Routines · 1 running · 1 result`, the parts with a zero left
  out (`flottille_protocol::routines`), counting the runs of every machine that has the project
  (Machines are one). Two exceptions: a run that asks the user
  something or holds a request for them is a row while it does, as any session that needs them
  (its notification opens it), and a run the user writes to becomes theirs (`agent.claimed`): a
  row of the sidebar from then on, as any session they started. Its notifications stay as they
  are: a run rings only when it has something to say, and the notification opens its result. Creating a
  workspace shows the preparation's progress and failure output, removing one asks first.
  **Work** is one column of the project's places: `main` first, then the workspaces from the
  newest to the oldest, in an order nothing changes (activity orders the sidebar, never this
  page). Each place is a block. Its row: a folder icon and `main`, or a branch icon and the
  workspace's name, whole, never cut for what follows; on its right, quiet chips for what
  describes it, its pull request (`#118` and its checks' mark), its ticket (`SHOP-42`), the lines
  it changed (`+120 −14`), or `no session` for a workspace where none works. On hover, three icon
  buttons fade in: ▶ "Run a task here", which lists the project's tasks (each with its tag,
  `server` or `check`) and runs the one picked in that place (`task.run` with its `workspace`),
  a task with parameters once their values are given in its dialog (`docs/projects.md`,
  "Parameters");
  + "New session here", which opens the dialog set to start there; and "⋯", with Open in editor, Link a
  ticket… (Change the ticket… once one is linked), Prepare again and Remove workspace…, which asks
  first and refuses, naming them, while sessions not ended work there. A workspace's second line,
  faint, says in labelled values where it starts from and where each repository stands (`from
  develop · api: 1 commit ahead, 5 files changed · web: clean`; a project of one repository does
  not name it), and the setup steps played. Under it, the sessions that work in this place and
  only they, each listed once, where it works: its title, then one mark only when it says
  something (running, needs you, waiting), else how long since it was active; a session that
  leads others says `2 child sessions: export-csv, checkout-retry`, each place a link that scrolls to its
  block; a led session says `↳ reports to <parent>`, a link to its pilot's session; a session that
  waits for the user has a second, faint line, the question or the request (the colour stays on
  the mark alone). A click on a session opens it. Then the task runs going on in this place, the
  user's and its agents': one row each, its task, its address as a link when it serves one, how
  long, and a Stop icon button whose tooltip names the task. At the bottom of Work, folded, `3
  ended runs`: the last runs that ended, each with its place (`in main`, `in checkout-retry`) and
  how it ended. A click on a run opens its drawer. A workspace with no session is its row alone,
  with its facts.
  **A project several machines have** (#1266) lists, after its places, the sessions of each other
  machine that has it, as the one list has them (`docs/remote.md`, "One list of every machine"):
  a block a machine, in the order its row marks them, whose heading is the machine's icon in its
  colour, its name and its state (`server · online`, `pc · this machine` on another machine's
  page of it), then its sessions, the latest exchange first, each with the machine's icon, its
  title and how long since it was active; a click opens it there. A machine with no session of it
  has no block; a block unfolds as its first session comes and folds away with its last, its rows
  unfolding and folding away as theirs do, and its ink fades while its machine is off. A session
  starts, and so the page that opens is the one of, this machine when it has the project and can
  run an agent (its role is a runner); else the one machine online that has it; when several do and this one
  cannot, the one the user chose for the project (window state, `sidebar`'s `starts`,
  `docs/protocol.md`) while it still can, else the dialog asks first, one line (`Choose where
  it runs: server or laptop.`) and Start waiting until its machine picker chose one; choosing in
  that picker is the choice kept, and the page of that project, when it is the one behind, becomes
  the one of the machine chosen. The
  project's settings have the same picker on their title's line, `Settings of` to a reader: the
  machines that have it, this one first, each with its state; choosing one shows that machine's
  settings of the project at once, their sections loading as they do here until that machine
  answers (never "No project yet."): the switch reads the project's settings, not the machine's
  sessions (#1614); a project just added there, which its machine's list does not carry yet,
  is read from that machine, under the loading veil. With the project on one machine only, it narrows away.
  **Pull requests** and **Tickets** (`items.md`) each count what they list, filtered on one row:
  `Open | Closed | All`, **Mine**, a repository for the pull requests, and a search by key or
  title (the quick switcher's matching, what matched in the accent); a line under the row says
  how many are listed, `128 open`, or `3 of 128 open` under a search. No sentence says how they
  are read. The list is about ten rows tall and scrolls inside its tab, the filters staying above
  it, keeps its place when it is read again and goes back to the top when a tab, a filter or the
  search changes; each row its number, title, state, CI mark, author, assignee and when it
  changed, and for a pull request of a workspace, `in checkout-retry`, coming, going and changing
  live with the `item.*` events and going with `items.forgotten`; a project with no forge says
  "No forge set for this project. **Choose one in Settings**", which opens Repositories, one with
  no tracker the same for its tickets, and a source that fails says why; a click opens the item's
  detail in a dialog: its description in Markdown, its branches, its checks with their links, its
  reviews and comments, an agent's marked "posted by an agent", and Open in browser;
  the project's Settings, a modal over the window as Settings is (#1145), titled with the
  project's name, its folder under it, opened from the page's Settings, from **Settings…** first in
  the menu of the project's row in the sidebar (a project of this machine or another's, the same
  entry and the same modal), or from a link to one of its tabs; in seven tabs (`reference/gpui.md`,
  rule 13), opening on the first.
  **Repositories** holds its **Repositories** (a count; "The git repositories of the project. Each
  workspace gets its own copy of each.", or for a project of one, "The project folder is the
  repository."): each a row with **Starts from** (`develop, then main`), **Remote** (`origin ·
  github.com/acme/shop`, or `local only`) and **Forge**, which says in one value the forge and the
  state of the command line it needs (`GitHub · gh · o*** ✓`, the account `gh` is signed in with on
  the machine shown, masked to its first letter; its version and the host in the tooltip; the repository on the forge said only when it differs from the remote's). When the
  program is not ready (or its token lacks a scope the repository's pushes need: `gh on server (user
  flottille) lacks the workflow scope: run `gh auth refresh -s workflow` there`, `forges.md`), that
  is the line that says what is missing and what to do: the command to
  sign in (`gh is not signed in: gh auth login`, with Copy), or the program's own page and a command
  to copy where one fits most systems (`forges.md`; Flottille installs nothing), and a quiet **Check
  again** on that line only. A repository the folder holds and the project does not name is a row
  of the list, `web/ found in the folder`, with Add; an empty list says "No git repository in this
  folder yet. Flottille looks again when you come back." No button checks the programs or detects the
  repositories: both are read when the tab opens, after a change of forge or tracker, and again each
  time the window takes the focus back while the tab is shown, in silence (only a line that changes
  moves). Under them, its **Tracker** ("Where the project's tickets come from."): **Tickets from**,
  `Nowhere`, `GitHub issues` or `Jira`, its fields, the state of `gh` or `acli` said as a
  repository's forge says it, and the tracker's key, Account and Key with its state and "Lend it
  to agents too" (`projects.md`, `vault.md`, "Feature keys"). **Workspaces** holds its
  **Folder**, with no sentence: **Where**, `As in Settings` (its line the folder it gives, relative
  to `~`) or `A folder for this project`, whose field unfolds under it; its **Branches** ("How new
  workspaces name their branch."): **Prefix** (its line `New workspaces get feat/<name>.`) and
  **Allowed names** (a regular expression; "Empty: any name. Anchor with ^ and $."), a warning
  unfolding under the field it is about; and its **Setup** ("Done in order when a workspace is made.
  Drag to reorder."): its steps, each with its kind, where it is done (`in the project folder`) and
  its time limit (`stops after 10 min`, chosen among durations), added with New step, edited, removed
  and reordered. **Tasks** holds its tasks ("Command lines the project runs: tests, builds, servers.
  Agents run them by name; you run them from a place's ▶ on the project page."): a line, where it
  runs and what it is (`Changes nothing`, `A check (tests, lint)` or `A server`), added with New
  task; a task's "⋯" holds Run, which runs it in the project folder, beside Edit, Copy to… and
  Remove…. **Instructions** holds its **Rules** ("What this project's agents are told, after your
  rules for every project."): **Rules for every project** above, read-only and folded, with Edit in
  Settings; a switch, "Use only this project's rules"; the project's editor, Reset to default, and
  Save once it changed, which folds away once it is saved; its
  **Commands** (a count; added from a list of the templates and a blank one with New command,
  edited, removed); its **Skills** (a count; a path picked in the project folder, or a text; New
  skill, edited, removed); its **Commit and pull request checks** and its **Pull request template**
  (`projects.md`). **Features** holds the same list as Settings', of the features that touch a
  project (Review, later the handbook): each row opens its page, with the project's switch
  and the values a project may set, each offering As in Settings first (`reference/gpui.md`, rule
  14); a feature off in Settings is a faded row whose line, Off in Settings, is a link. **Vault**
  (the last of the six, Usage later) lists the entries the project sees, its own first, then every
  project's marked "Every project", each the row of Settings, Vault (its name, its project, what
  it is for, never a value; one list pattern), with **New entry**, which opens the vault's
  own dialog over this tab with "Seen by agents of" set to the project (still changeable), and a
  click on a row, which edits the entry in that same dialog (an entry of every project says so on
  it); the tab is never left, so closing the dialog leaves the user on it. The list follows the vault's changes live, its rows
  unfolding and folding away, and an empty list says so. A field saved
  on its own shows its Save only once it changed (rule 4);
- Settings, a modal over the window (#1145): the page under it stays drawn and is where it was
  once it closes (Escape, its close button, a click outside), its title and the machine's picker
  in its header, and an edit inside opens its own dialog above it, which Escape closes first. Its
  tabs are by subject, across the top (`reference/gpui.md`, rule 13; layout A):
  **Agents**, **Approvals**, **Features**, **Notifications**, **Vault**, **Machines**,
  **Usage** and **General**, one shown at a time, as in a project's settings. It opens on Agents;
  a link to a section opens its tab with the section in view (an old link to General's machines
  section, `general#machines`, opens Machines). A new part is a section of one of these tabs
  until it grows sections of its own; a part the user turns on or off is a row of Features
  (Routines' global settings are its section **Routines**, with 0.5). Nothing is typed on a page:
  a section says the state and holds the buttons, and every edit is a dialog of the window's
  host.
  **Agents** holds six sections. **Providers** (a count; "The agent programs Flottille can
  start. Each signs in with its own login."): one row per provider, its switch labelled with its
  name (`Claude`), its version as a tag (the path of its program in the version's tooltip), and
  one line saying its state once: `Ready · signed in` (or `signed in with an API key`), `Not
  signed in: run claude login` (the command in a block to copy), `Not found on this machine` with
  a link to how to install it, `Off: sessions that run keep running`; its usage limits are its
  accounts' (below), but on a machine of before, whose row says the active account's on one line; a warning is one faint line
  with its icon; Check again, secondary, in the section's header. It names no file of the
  configuration, no path of a login file, no environment variable. **Accounts**
  ("Each account is a folder where its program keeps a sign-in. New sessions of a program start on
  its default account; a running session keeps its own.", `docs/agents.md`, "Accounts"; #1772,
  #2652): one list for each program that is on and has accounts, under its name (a count) with its
  own **Add an account**, secondary, whose dialog knows its program (Name, Folder, Add, and the
  command that signs the account in, `CODEX_HOME=<folder> codex login`, with its copy button, which
  unfolds once there is a folder and follows it); one row per account, its name, its folder from `~`
  as a tag and one line, `Signed in` or `Not signed in: run this in a terminal` with that command in
  a block to copy, which unfolds while it is not signed in and folds away once it is; under it one
  bar for each limit the account has, and no other (some plans have the week alone), with its words
  (`Weekly limit: 22% used, resets at 13:00`), once a session on it said them; a row's "⋯" holds
  Remove… (a confirmation), the first account has none. Once a program has two, the one its new
  sessions start on is marked **Default** and the others offer **Make default**, quiet. The first
  account, `Default` for the daemon and the command line, is shown as **First account** by the window
  and the phone wherever it is named, so that Default says one thing. While a sign-in variable is set
  where Flottille runs, one line above the list of its program says that every session of it signs in
  with it, whichever account it starts on (its name, never its value); under OpenCode, whose accounts go
  over it, it says that each uses it for what it is not signed in to. A program turned off takes its
  list away; with none on, a dashed line says so. A machine whose Flottille is too old to say how to
  sign in or the limits of each account has Claude's list alone, without bars. A session's root line
  in the rail says the account it keeps after its model (`codex · GPT · Work 1`) once there is one to
  tell apart.
  **New sessions** ("What a
  session starts on when its project says nothing and you pick nothing: left alone, the provider's
  own recommendation."): one `ModelChoice` (rule 15), one button for the provider, its model and the
  effort, opening on the provider's recommended model and effort, chosen and
  marked `recommended`, never a row named "default". Choosing the recommended model of the first provider back clears the choice
  (`provider.set_new_session`, `docs/agents.md`, "Providers": the project's file first, then this choice, then the last
  pick in the composer, then what the provider proposes); a model or an effort its provider no
  longer offers falls back to what it proposes, and one line under the select says so, once. Under
  it, **Mode**: a segmented choice, Ask, Auto or Full (Full in the alarm colour), with its hint
  ("Sessions agents start, and children, keep their own rules."), which the machine keeps
  (`provider.set_new_session_mode`) and the dialog that starts a session shows before its first
  message (§7.1); while Full is chosen, a note under it says once what Full lends ("In Full, a
  session's commands run as yours, as in your terminal: nothing is held back, the vault included."),
  which unfolds and fades in, and folds away with its gap. It
  enters with the page's other sections and its fold of the line fades in and out. **Session
  titles** ("How sessions are titled, for every project unless it has its own rule…"): the user's
  title rule as a value row ("None" while there is none) whose Edit opens its dialog, one labelled
  field and Save; a refusal is said under the field, and the row's words fade
  to the new ones (`provider.set_new_session_title_rule`, `docs/tools.md`, "The session's title").
  A project's Settings, Instructions, holds the same section for its own rule ("The global rule"
  while it follows it). **Rules for every project**
  ("What every agent is told, in every project. A project adds its own, or uses only its own."):
  its editor, Reset to default and Save once it changed; once saved, Save folds away: the agents
  started from now on follow them. **Long tool results** ("A longer result reaches the agent as
  its start and its end; the agent reads the rest when it needs it."): **Cut above**, a narrow
  select, 4,000 to 32,000 characters, 8,000 by default, or Off ("Every result goes to the agent
  whole."; `tools.md`, "Long results"), part of the core and not of an extension, which moves to
  Usage's savings when Usage comes. **Sessions**, with no sentence: a switch, "End inactive
  sessions" ("Ends a session idle for the days below. One with work waiting is never ended."),
  off by default; switched on it chooses 7 days and **After**, a select of the days, unfolds
  under it: 1, 3, 7, 14, 30, 60 or 90, and what a file edited by hand says (`sessions.set`,
  §5.7); under it a switch, "Resume when a usage limit resets" ("What waited goes then, in one turn.
  A session or a bot can choose otherwise in its bar."), on by default, §5.9.
  **Approvals** holds the **Auto judge**, drawn as a feature's page (`reference/gpui.md`, rule
  14): its switch, "Let a model decide in Auto" ("The rules let through what is known to be harmless;
  the model allows the rest or asks you. It never denies."), its usage line ("Used by sessions in
  **Auto**, chosen in each session's composer. Base calls always come to you."), then its model
  (`ModelChoice`, rule 15) and the line "Each decision is a turn of this model, on your own
  quota." The switch off is "No judge" (`judge = "none"`, §7.1): no entry of the select says it.
  A judge Flottille picked is said once in a notice, with Open Settings, which opens this tab,
  and Dismiss. Under it, **What the judge is told** ("Added to Flottille's own instructions,
  which always ask before anything destructive."): its editor, Reset to default and Save once it
  changed; a link to the guidance opens this tab with the guidance in view.
  **Features** is the list of the parts of Flottille the user turns on or off (`Subpage`, rule
  13): Review, Compaction, then Connections, Web (the web tool: its search's Brave Search
  key, `vault.md`, "Feature keys") and later the handbook, one row each with its icon, its state
  as a tag (`On`, `Off`, `2 on`, the web's provider asked first) and one line saying what it is
  for; a click opens
  its page in place of the list, under the path `Features / Review` (`docs/extensions.md`, "In
  the window").
  **Vault** holds the entries, one fold per project that sees them ("Every project" first, then
  each project), within it a fold per group of the user's (alphabetical), the entries with no
  group last (`vault.md`, "An entry"), then **Feature keys**, folded: the keys Flottille's features use,
  read-only, each with a link to its setting (`vault.md`, "Feature keys").
  **General** holds first **About you** ("What every agent is told about you, before the rules, and
  what an agent writes for another one follows. Each field is optional."): the page says **Name**,
  **How to refer to you** and **Anything every agent should know**, each labelled, its value or
  "Not set", and holds Reset, which forgets all three, and **Edit**, which opens its dialog: the
  three fields, Name ("What agents call you."), How to refer to you ("One line: he/him, she/her,
  they.") and the notes (free text, at most 8,000 characters, its placeholder invented examples),
  each marked optional, and Save, enabled once a field changed, which closes the dialog. A save or
  a reset is seen in the section, which the agents started from now on read, and is a toast only
  when the other machines have it later; the section enters
  with the page. With a hub, About you is also Settings of **All machines**, whose
  values every machine uses unless it changes a field, each field saying which it shows, All machines
  or This machine (`remote.md`, "Settings for all machines"). Then **Appearance**, with no sentence: **Colours**, Omarchy or Flottille, and for
  Flottille **Shade**, Light or Dark, unfolding under it, each a segmented choice; off an Omarchy
  desktop the Omarchy choice is shown disabled, its tooltip saying why. Then **Workspaces folder**
  ("Where new workspaces are made. A project can choose its own."): **Where**, radios `In
  Flottille's data folder`, `Beside each project` and `A folder you choose`, each line the folder
  it gives relative to `~`; the last opens the dialog its **Folder** is typed in, and once kept
  the page says the folder under the radios with **Change** (`docs/projects.md`, "Where the
  workspaces go"). Then **Hidden** and **Projects from other machines**, whose folder is
  said on the page with **Change**, its dialog, and Use the data folder. Then **Check
  Flottille**, then **Version** (`releases.md`, "Updating"): the build, the **Channel** as a
  Stable, Beta or Next choice that acts at once, the line saying what Next is under it (an alpha
  said with its branch and a way back), the
  update and its actions. Last, under the version and the update, **Developer mode**, with no
  sentence: a switch, "Log what Flottille decides" ("Why each call was allowed, held or refused,
  one JSON line each, secrets masked. For working on Flottille."), off by default
  (`developer.md`), and the path of its log unfolding under it; below it a second switch, "Record
  timings" ("Where the time goes when Flottille is slow: methods, counts, sizes and durations,
  never a text of yours. To send back."), off by default, under which unfold the summary
  `flottille timings` prints, the file's path and **Copy summary** (`developer.md`, "Timings").
  **Machines** is Remote (`remote.md`), and nothing of it is typed on the page: a section says the
  state and holds the buttons, and what is typed, or what a request shows, is a dialog of the
  window's host. First whether remote is on: off, a notice ("Remote is off. This machine can join
  a hub and link to your other machines.")
  and **Turn on**; on, a **Remote** switch ("Turn it off and the links close; this machine stays paired with
  your hub."), whose off asks once, in the one confirmation dialog. The notice folds away and the
  settings unfold, and back. Nothing listens and no address is given: every link goes through the
  hub (`remote.md`, decision 3). While this machine is in no hub,
  **Connect to your hub** opens its dialog (the code `flottille-hub pair` printed and the card this
  machine proposes, the refusal under its fields, the devices listed when it is done); a device is added on
  the hub's host, never from a device. Then the hub's state and **Devices** (Rename is a dialog).
  **Usage** (`usage.md`) is what the machine's agents used, read from `usage.stats`: first the
  **Period**, a segmented choice of 7, 30 or 90 days (30 when it opens), and the **Project**, a
  select of every project or one, with Check again; then **Cost per merged task**, a list of
  labelled values (the cost, the tasks merged, failed and in progress, the cost per review with
  how many, their agents, efforts and share of a merged task, the weighted tokens with the share
  of cache reads), and one line, only when there are some, saying that the tasks of projects with
  no forge have no known outcome and are left out; then the weighted tokens **By day** (the newest
  first), **By model** and **By tuning** (the most used first), each part a row with its amount,
  the share of it that was cache reads (or, when none of its prompts was long enough to cache,
  that they were too short: `usage.md`, "The small model and the cache") and a meter against the
  largest; **By purpose** (the most
  used first), each purpose a row with its amount, its share of the total said and drawn as its
  meter (and, as by model, that its prompts were too short to cache when they were); **By session**, the costliest sessions by title, the rest in one row, a row opening its
  session. Each part waits behind its skeleton; a new period or project reads them again, the
  rows unfolding staggered, folding away and sliding, a number that changed fading back in. Bars of a chart are not drawn here until
  the kit has one;
- a session page: the root's conversation, live (messages, the user's own as selectable as the agent's, thoughts collapsed (their head says how long the thinking lasted, from the event before it
  to the one after it, and no time when it lasted less than a tenth of a second), what it did
  between two messages, folded to one line that says how many steps and how long they took, how many failed, who let
  them through; open, it is **one line for each step, which opens alone** (#2686):
  `Read src/a.rs`, `Searched for waitFor`, `Changed src/a.rs +4 −2`. A step opens on what it was
  asked and the start of what it answered (2,000 characters at most), a file it made on its lines, an edit on its
  diff; files read one after the other are one line, `Read 6 files`, which opens on a line for each.
  An edit or a command has one line, its own, never that of its call too. A step not done yet, or that
  failed, says so by the mark in the place of its icon. A result cut at the source says so on its step, with the number of characters left out. The children launched, a session started for the user as one line, `started the session "<title>"` (it is no sub-agent), reports, each folded to one line until a click unfolds it), one line for each command a
  tool call ran (`Ran npm test`, how it ended, how long: a click opens the output panel the
  rail opens, and the output itself is only there; the rail's own row for a command of the root
  agent does not name it, the conversation being the page it is on), **its change beside its talk**:
  the button of an edit's line opens that file at the right of the talk, with every other file it
  changed folded under the same title, each opening on its edits, or all of them at once (Open all).
  It is made of the session's own edits and of the files it made, as far as its talk was read, and it
  says that a file it wrote over whole (what it held before is not known) and what a command changed are
  not in it; an edit held for the user joins it once it is made.
  It follows the session while it is shown. One line for each request that reached the
  user, neutral ("Request #1 · Run pnpm test", which lights its card above the field, then, once
  answered, the outcome), one quiet line, with no button, for each request of the agent for a vault
  entry (`asked for the vault entry hippocampe-key · waiting for you`, then `… · saved` or `… ·
  dismissed`, staying in sight: it is the conversation's record of what the user decided), each picture sent inside the bubble of its message, above its words, an
  agent's ` ```mermaid ` fence drawn as a diagram in the window's colours (redrawn when the theme
  changes), in a card headed `Diagram · mermaid · <kind>` with Diagram | Source, copy the source
  and open larger in the picture viewer (a click on the diagram too); it is drawn at its own size,
  narrowed to the card's width but never below the scale at which its text matches the message's
  code text, and a diagram taller than 480 px (or still wider than the card) scrolls inside the card
  as a long code block does, never shrunk to it (#1940); still streaming it is its
  growing source with `Drawn when complete`, which cross-fades into the drawing once the fence
  closes, and a fence that cannot be drawn (or over 12 KB, 400 lines or 3 s to draw) stays its
  source with one line saying why. Only the conversation draws it, not a text of a forge. The diagram
  is text in the message: each machine draws it, nothing else crosses the link (#1731), an
  agent's ` ```chart ` fence (JSON: `type` bar or line, `title`, `unit`, `x`, `series` of `name`
  and `values`) drawn the same way as a chart, in a card headed with its title and `chart · bar`
  or `chart · line`, with Chart | Table, a legend, a tooltip on hover, and copy, which copies the
  table (a bar chart takes one series, a line chart up to six; streaming and a block that cannot
  be drawn behave as for a diagram, #1732), a fenced block of code whose info string names Rust,
  TypeScript, TSX, JavaScript, Python, Go, JSON, Bash, TOML, YAML, CSS, HTML or diff (or a usual
  alias: `rs`, `ts`, `js`, `py`, `sh`, `shell`, `yml`) coloured in the kit's syntax inks, highlighted
  once off the UI thread and fading in, another language, none, a block over 32 KiB or one whose
  fence is still open while the reply arrives staying plain, copy and a selection reading the plain
  text (#1806), a
  message another session sent with `session_send` marked with its sender ("from <session>") and
  folded to its first line until a click unfolds it (the card keeps one width while it folds and
  unfolds), and
  the same message in the sender's conversation marked with whom it went to, never as the user's;
  in both, the session's name is a link that opens it (an ended session too; a session that no
  longer exists is named with no link);
  while the agent still writes a reply, its end is drawn as what it is about to be: an emphasis, a
  strike or a code span not closed yet is already styled, a link still arriving is a link (with
  nothing to open until its address is whole), markers at the very end and a table's header wait
  for what says what they are; a finished reply is drawn as written;
  a hover on a message (the user's, the agent's, another session's) shows, under it, its date and
  time and a Copy icon button (a toast says it is copied); each step the Auto judge let through
  says "allowed by the judge" (a ticket or a pull request created included), and the folded line
  of its steps says it too; an ask of the root to the user (`ask`, §4.3), while it waits, is
  **docked above the composer**, always in view, never scrolled away with the conversation: its
  card stands on the composer, as wide as it. The card and the composer never overlap: the conversation
  gives up its room to the card first, keeping 160 px when it can, and a card taller than the room
  scrolls its questions inside itself, its header and its footer (Answer, `n of m answered`)
  staying in sight and clickable: a bar and the edge that fades say so, what has the focus (a
  note, a field that grows by a line) is brought whole into sight, and the wheel over the card
  scrolls it, then the conversation once it cannot go further. The page lays the card out before
  the conversation, in the same frame, and keeps no height of it from one frame to the next: the
  card stands at the same distance from the composer in every frame, moves up with a line typed
  in it and does not move when a message comes. The card shows **one question at a time**:
  above it, Previous, `2 of 4` and a dot per question (filled once it has a choice or words, the
  one shown longer), and Next, which stay in sight above the questions; `←` and `→` move
  too while the focus is on the card and not in a field. Picking an option of a single-choice
  question moves to the next question still unanswered; a several-choice question moves on with
  Next. So "+ Add a note" is offered under the options before a choice too (a note alone is no
  answer, and stays when the choice is let go), and Previous brings a question back with its
  choice and its note. "Something else…" and Answer are as the card always had them, Answer once
  every question has a choice or words; `Ctrl+Enter` moves on: on a question that is not the last
  one still unanswered it goes to the next unanswered question (as Next does), and once every
  question has an answer it sends (Answer). The footer's hint says what it does now
  (`Ctrl+Enter  Next`, `Ctrl+Enter  Answer`), its word cross-fading when it changes. The asks are the root's: the dock is
  the session's, not its page's, so what the user chose and wrote stays while a sub-agent's
  conversation is shown (the dock still shows) and when the page is left and opened again. At its
  place in the conversation, one short line, `Asked you 4 questions · answer below`, a link that
  brings the focus to the card, whose ring lights once, and unfolds it if it is folded. A ghost icon
  button at the right end of the card's header, after the time, always drawn (one question or
  several, paged or not; "Fold the question" / "Unfold the question", its chevron turning), folds
  the card to that header, and so does a click on the header's empty space, so that a long card leaves the message above it in sight: the title,
  the `asks you` tag and the count stay, the steps, the questions and the footer fold away, and
  what was chosen or written is kept, the card going down into the composer as one sheet; once every question has an answer the footer stays, so
  Answer is one click away. The fold is the card's own, and a new card comes unfolded. While its question waits it stays as the user left it: when the
  page is left and opened again (a folded card then takes no focus), when another question comes beside it, and after the window starts
  again (#2329, kept by this machine's window for a session or a bot of any machine); an answered one forgets it. Before it, a cross ("Close without an
  answer") closes the ask with no answer (`docs/tools.md`, "Answering an ask"), off once an answer
  went; on a narrow window the header leaves the time out for them. Answered, the card leaves the dock
  at once, whether the agent works or not, for the place of a message of the user: the card folded to the answers (each question on one line, what was
  chosen and written under it). While the agent has not taken them, it stands where a message waits, under the conversation, with that message's line ("Queued · after
  this step") and its Send now, Edit and Cancel; Edit and Cancel bring the card back to the dock with its choices and its words, Edit
  giving it the focus. The state is said there alone: the row stops saying that a question waits. Once the agent took them, the line goes and the answers are a
  message of the conversation, where they were; a session that ended before it read them leaves them there, tagged "not read". Several asks waiting, the dock shows the oldest, the next
  sliding in once it is answered; a page opened while an ask waits (the sidebar's "needs you")
  gives the card, when it is not folded, the focus unless the user has begun to write in the composer meanwhile, one asked
  later never takes it from the composer, and once a card that held the focus is answered the
  next one takes it. The dock unfolds and fades in, folds away once answered; a question, and
  the steps above it, slide in from the side of the move over `PANEL`; the dots' changes fade;
  the line unfolds. A message the user
  sent while the root works stays under the
  conversation, above the composer, drawn as waiting (quieter, with its pictures as small
  thumbnails, and one short line, "Queued · after this step", whose tooltip says "Sent when the
  agent finishes its step"; a bot's never waits so, nor the answers of its card: it takes them at once,
  `docs/bots.md`), each under the one sent before it. **Its place is chosen once, as it is sent**
  (#2439): there when a turn runs, the bot tidies its memory or something waits there already, else in
  the conversation, where it stays even if the daemon holds it after all. Read, it leaves the list in
  the very frame the conversation draws it in, its room folding away empty: never drawn twice.
  Wherever the conversation was scrolled, sending scrolls it to its end, as the button back to the
  end does, and what comes after is followed (#2613). It waits there,
  until the root reads it between its turns and it is a message like
  the others (the queued deliveries of `agent.tree`), with three buttons while it waits: Send now (stops the
  root's turn and hands it this message next), Edit (takes it back into the composer, text and
  pictures, after what is typed) and Cancel (takes it back); the daemon checks that the root has
  not read it in one transaction, and says "already read by the agent" in a toast if it has; and a composer that writes to the root (it carries 20 pictures at most; a refusal, of a picture or of a message, is a toast and never changes the composer's height; what appears in it unfolds and what leaves folds away), with the session's mode
  (an Ask, Auto or Full select with each mode's line, with a warning icon when Auto has no judge, its pill in the
  alarm colour on Full, each step Full let through saying "allowed by Full mode") in its bar, whose Stop
  button, in Send's place while a turn runs and Send has nothing to send (the two cross-fade), and
  `Escape` interrupt the turn that runs (the agent stays), which grows with its lines up to
  about ten and then scrolls, and takes pictures and any other file (pasted from the clipboard, dropped from a file or
  picked with Attach: thumbnails with a remove button, sent with the message as ACP image blocks,
  stored in Flottille's data folder so the conversation shows them again; said in one sentence and
  left out when the session's agent takes none). The thumbnails are one row above the field whatever
  their number (#2120; the kit's `ScrollStrip`): it scrolls sideways, with a mouse's wheel too, and
  glides to one just attached, each with its name and its size under it (whole in its tooltip);
  Shift+Tab from the field goes over them, each brought into sight, Enter opens it and Delete removes
  it, and the focus goes back to what had it once the large picture closes. A picture is also a chip
  in the text where it was put, at the caret (an image glyph and `Image 1`, no more: twenty of them
  take a few lines), the same number on its
  thumbnail, numbered from 1 in the order of the chips: removing the chip removes the picture, the
  thumbnail's remove button removes the chip, and an undo or a paste of the chip within the
  composer brings the picture back. The message is sent with each chip as its marker,
  `[Image 1: photo.png]`, and the agent reads each picture right after its marker (the ACP blocks
  interleave: text, image, text); a message in the conversation, and one that waits, shows the
  chips in its text, a click on a picture's chip opening it as its thumbnail does. A draft keeps
  its chips (and survives the window, "What survives a close" below), and a message taken back
  comes back with them, its markers read back as chips. A long text pasted (more than 4,000
  characters or more than 80 lines) is not put in the field: it is attached as a text file, a chip
  `pasted-text.txt` with its size where it was pasted (removed as one, like the others), and a
  toast says "Large paste attached as a file · Ctrl+Shift+V to paste it inline" the first time;
  Ctrl+Shift+V always pastes inline. The daemon masks the text, writes it whole in the agent's
  folder and the message names the file where the chip was (`[Pasted text 1: pasted-text.txt · N
  bytes · read it at <path>]`), so that the agent reads it with its own read tool; the message in
  the conversation shows the chip, and a click opens the text in the large modal, read-only. The
  same holds in the dialog of a new session. **Any other file** (#2132: a PDF, a document, a log, a
  CSV) is attached the same way, pasted, dropped or picked: a chip where it was put (a file glyph,
  `File 1`, its name and size), numbered from 1 among the files in the order of their chips, as the
  pictures are among theirs, and a tile of the same strip, in the order of the text (a file glyph and
  its type, `PDF`, over its name and its size; Tab reaches it and Delete removes it); removing the
  chip or the tile removes the file, and an undo brings it back. The message is sent with each chip as its marker, and the daemon keeps the file in
  the agent's folder and says in the marker's place what the agent reads: the file itself when it is
  text (masked), the text extracted from an office document or a PDF, or that no text could be
  extracted (`docs/protocol.md`, `agent.send`). A pasted text that is nothing but full paths of files
  of this machine (`/…` or `file://…`, one per line, 20 at most) attaches those files, in their order,
  as a drop does (#2316: a file copied in a file manager may come as its path alone), and a toast says
  "File attached · Ctrl+Shift+V to paste its path" the first time; with other words, a relative path,
  a folder or a path that is not there, it stays text. A PDF's text is all the agent gets of it; a scan,
  which has none, is shown as a document once to an agent that takes one (Claude does), 20 pages
  and 5 MiB a session at most. A message carries 20 files at most, 20
  MiB each, 50 MiB together; one over it, an empty one or a folder is refused in a toast that says
  why. In the conversation a click on the chip opens the file with the system's default handler,
  from a copy on this machine whichever machine the session is on; one a desktop would run (a
  script, a program) is not opened. A message taken back to be edited keeps its files; one whose chip is then removed is
  deleted when the next message is sent, since an undo may bring it back until then. A machine that runs a Flottille from before
  this says to update it, and the message stays to be sent again. A passage of a message of the conversation (the
  agent's, the user's own, a led session's) is answered in place (#1933): selecting it shows a
  **Quote** button by the end of the selection, fading in and away, and standing while it is
  pressed however long, clickable from the first frame of its fade-in where it stands (it never
  moves under the pointer, and a press on its edge is its click), and kept while a click goes on
  a sequence (the triple click that selects the sentence after the double click that selected a
  word), standing for the final selection (`Ctrl+Shift+Q` does the same). It goes with its
  passage in the same frame, whatever moves it: a scroll, a message that comes, a step that
  unfolds above, the window resized. It fades out where the passage leaves the conversation's view
  and in again where it comes back, the selection kept, and stays inside that view: never over the
  header nor the composer, under the passage when there is no room above it (#2440). Quote puts
  the passage in the field as a chip where the caret is, as a picture's (#2122): `Quote 1`, its first words
  between guillemets, a × that removes it as Backspace over it does, an undo bringing it back;
  several are numbered in the order of the field. The selection is cleared and the caret goes
  right after the chip, ready to answer. A quote is in the message as a picture is: its chip is
  its marker where it stands (`[Quote 1]`), and the agent receives plain Markdown in the order the
  user wrote, each marker the passage whole as a block quote on lines of its own with a blank line
  after it (`I agree with` / `> passage` / `` / `but not with`), and nothing of the window
  (`docs/protocol.md`, `agent.send`). A `[Quote 1]` typed by hand stays words.
  What works in a message works after a chip: a command, a picture, a large paste. Several
  passages, of one message or several, can be quoted before sending. A chip copied and pasted
  in another session's composer, or in the same one after its message was sent, still quotes its
  passage; pasted in the new-session composer, which takes no quotes, it is its words (`Quote 1`).
  The message sent and a waiting one show each quote as its chip where it was put; a click on one
  glides the conversation to the message it was written in and lights it briefly, reading the
  pages before when it is no longer loaded. A message of an older window, whose quotes carried an
  answer and no marker, is read and drawn as it was: each block quote with its answer under it,
  above the text. A draft keeps its chips where they were, and a message taken back brings them
  back there; an older draft or message brings its quotes back first, each answer after its chip,
  as the agent read them.
  A click on a picture, in a message or in the
  composer, opens it in the large modal: at its own size, scaled down to fit the window and never
  up (a diagram sized by its view box), with the arrows (keys and buttons, "2 of 3") through the
  message's pictures. Its header says the scale (`38 %`); `+` and `−` (buttons and keys) step it
  through fit, 100 %, 200 % and 400 %, `−` down to fit and disabled only there, Ctrl and the wheel
  and a touchpad's pinch zoom around the pointer, and Fit, `0` and a double click come back to fit.
  Larger than the window, the picture pans by a drag, the wheel and the arrow keys (which then pan
  rather than go through the pictures); zoom and pan ease over `PANEL` (#1940); what the root does while a turn runs (`Thinking…`,
  `Writing…`, `Running <tool>…`) is said in the same bar, where the words cross-fade as they change,
  and goes with the turn. A running agent is
  drawn by its icon alone, in the tree and in the rail: no text badge, nothing in the header. In the
  composer, a word at the cursor that starts with `/`, anywhere in the message, lists the project's
  commands, filtered as the user types: picking one completes that word into `/name `, a chip in
  the text (the kit's `TokenField`: the caret steps over it, Backspace or Delete takes it whole; a
  `/name` typed by hand becomes one once its word is finished), and sending
  it sends the commands' instructions with the message as it was written (a `/word` that names none
  is sent as text); the message and the queued message show what the user typed, each command as
  the same chip, and nothing of what the agent received (`agent read --json` keeps it); the header says the session's title and its place,
  and no state; a rail with, from its top, the session's tree of agents and the sessions it leads (above, "A pilot sums up"; each agent's row with the share
  of its context the agent used, a percentage beside a thin bar, at the right of the name's line so that the second line has the whole row's width and is cut, with its whole text in a tooltip, only when it cannot fit; the session's own
  agent says only what it runs on, the others their name over their model, their effort (by name, `Sonnet 5.5 · medium`) and what they do; a review is one such row, `Review, round 1` over `3/4 checks · 2 findings`, with a chevron at its right end that folds its checks and its findings, folded until the user unfolds it, as every row of the panel that holds agents (#1804); the composer's bar does not say
  it; under the composer's field, one picker says the provider (not changeable), the model, the
  effort and, once there are two, the account, the start composer's own: a change chosen while a turn runs waits for its end,
  and a dot on the picker says it until the agent took it, saying when it applies,
  nothing under the bar), its workspace (labelled lines: each repository with its changes, branch, commits ahead,
  files not committed and setup steps played, its pull request, its ticket; one sentence for the
  repositories with no forge; its actions in a "⋯" menu, the same as its place's on the project page, with
  Open in editor and, for a session in a workspace (one in the project's folder is offered Open in editor only), Link a ticket… (Change the ticket… once one is linked), Leave the ticket (only while one is linked) and Remove workspace…, which
  asks as the project page does, the dialog refusing it, with the sessions named, while sessions not ended work there; while it runs the section says it is
  being removed, and once removed it folds away, the page staying) and facts, and its runs. **What waits for the user stands above the composer** (#2683), on a
  bot's page as on a session's, the one place of the page that says the user is needed: each request
  that reached them, each vault entry an agent asks for, and the oldest ask, in one stack, the oldest
  first, with their count over it once there are two (`3 wait for you`). The stack is as wide as the
  field, takes what the conversation leaves it (160 px are the conversation's; on a page too low for
  that they share it by half), and scrolls past that. Nothing of it takes the focus from the words being typed;
  Tab reaches each of its controls. **A request's card**: the icon of what the call does, its title and its
  effect, "Can be undone" with its sign when it is certain (`docs/tools.md`, "What a request says");
  who asks and the reason they gave; the whole call, wrapping over as many lines as it takes; then
  "Details", **No** and the action, in the colour of a danger when it deletes or removes. "Details" unfolds the
  rest (what the judge said, why it was held, one sentence for each reason, who asked and the request's number, and for a base card the
  sentence that says why it always comes back). **Who asks is named when it is not the agent whose page it is**
  (`The session “Export” says`, `The agent “Reads the code”, for “Export”, says`, `… asks` when it gave
  no reason), never by an id, and the name shows its conversation as its row in the rail does. **Its machine is
  off**: the card stays, its buttons off, with one line, `server is off. You can answer when it is
  back.`, and **See Machines**, in the place of the bot's own card that says so; once it is back the line folds away, the buttons
  wake, and a toast says who still waits. A card its machine cut says how much is missing,
  in the one control that opens it whole (`Show 3 more`); the removal of a workspace that would lose something lists
  the first lines of it by cause, short (**Lost for good**: not committed, in no repository,
  repositories and commits on no branch; **Kept on this machine**: the commits that stay on their
  branch), only the first heading in red, and has **Remove…** in place of its action: its confirmation lists them all, and its **Remove and discard**
  answers the words it shows, waiting for the new ones when the card is reworded meanwhile, and for
  Show all when its machine cut the list; the click on a bot whose dot says it waits, and the click on a
  notification that asks something, open the page on its first card, lit;
  an agent's request for a vault entry is a card
  of the same stack (its entry, where the secret goes, its project and its reason on lines,
  "Details" for what it is for, what it is bound to and who asked, and Dismiss and New entry in
  the place of No and the action), marking its session's row and
  ringing as its settings say; a card arriving unfolds and one leaving folds away;
  a base card stands apart by its "Always asks", in the quiet ink: a request that waits is never drawn as an error, and a denied one is recorded in the error ink;
  a held launch that needs files the receiving machine lacks lists them on its card, `From pc →
  to server · app · 2 files` (the caller's project), a sentence saying what Allow does with them, one step each (the file, its
  vault entry, its mark and one word: `Waiting`, `Making…`, `Sharing…`, `Shared`, `Not made`,
  `Not shared`) and a last one, `Allow on server`: its action makes and shares each file in turn, then
  allows, the steps' marks and words fading as they change, the buttons off meanwhile; a step
  that fails says which file and why on the card, the launch still held, and its button becomes Try
  again, which resumes at that step (`docs/remote.md`, "What travels"); allowed, the card shows
  its marks a moment and folds away, the request's line, where the page still shows it, recording
  `Allowed · 2 files shared`; an answered card leaves, answered here or on another device. The
  root's row menu (a right click on it) holds End session, the only way the window ends an agent: it ends the root
  and its tree, after a confirmation that counts the agents that end. When the session is a pilot,
  the same confirmation lists the led sessions that end with it, in its project and in others,
  by title and project, each saying what its workspace holds that is not saved (`uncommitted
  changes`, `commits not pushed`, `cannot be checked`), and its button counts the sessions
  (`End 3 sessions`): one confirmation, never one per session. The list is read once the dialog
  is open (`agent.ending`) and unfolds in it; the ended rows leave the project's level for the
  "Ended" group with their animation. An ended session leaves its
  place in the sidebar for the "Ended" group, folded, at the foot of Your sessions (its rows say
  their project). Unfolded
  it takes at most eight rows, or 35% of the window's height when that is less, and its rows
  scroll inside it, the most recently ended first: every session still kept to be resumed, and
  the 50 others that ended last; an older one still opens from a link to it (#1744). Those a bot
  launched are in a group of their own in its page. **Blocked
  by others**: a session at rest (not
  in a turn, asking nothing of the user) whose open subscription waits on a person, a review asked
  of someone else than the user and not given yet or a ticket assigned to someone else, is blocked
  by them (`blocked` on its line of the tree, derived by the daemon from the items it keeps, never
  set by hand; a check, a run, a wake or a led session it follows is `waiting`, as before, and a
  person is a named human, never a CI, a bot or the user). Its mark is a person's silhouette in
  the `away` ink, its line 1 what it is about as every row's, its line 2 `waits for Maya ·
  review of #123` (the words alone on the line, in the `away` ink, cut with an ellipsis inside
  the row and whole in a tooltip, fading as they change; a row that stops waiting gets its usual
  line 2 back, the words swapped by a fade). A blocked **root** stays a plain, visible row of its
  project and keeps its place there (#1694, replacing the move to the foot of #1530): a session
  at rest between two turns may still be the one the user works in (its dev servers running), and
  no state moves a row; the order stays by last exchange, as for any session. There is
  no group, no fold and no count for it, and nothing of it is kept with the sidebar's folds. Its
  mark and its line 2 say the wait, changing with the kit's motion (a cross-fade), and it stops
  waiting by itself when its subscription fires (the agent takes a turn) or the person answers. Its project says
  nothing of it, whose dot is for what waits for the user. A **led** session that is
  blocked stays under its pilot, which speaks for it. The
  page of a blocked session says nothing above its composer and nothing in its header (title and
  place only): its Workspace section, in the right panel, holds a ticket line under the
  workspace's (the key, its title or what it is about, and an icon button `Open <key>`) and,
  under the ticket it waits on (or under the pull request's line when it waits on a review), the
  wait: the person's mark and `Waits for Maya · since 14:02`, its tooltip `It comes back by
  itself when Maya answers.`; both unfold and fade in and fold away and fade out. Its row in the
  Agents panel takes the person's mark in place of the clock and keeps `waiting for ticket
  <key>`. The phone says it as the sidebar does, and its page says the wait under its top bar,
  having no Workspace section (`remote.md`, "The Android app", #1478).
  An ended session's page shows,
  in place of the composer, why it ended and Resume when its agent can resume or load its session
  (`agent.resume`), enabled once its process is gone, which brings the composer back; that bar is
  where it says it ended, not its header, and its conversation says it ended, then resumed. A
  failed root whose session is known shows Resume too. A turn that failed for a reason that
  leaves the session usable (an expired login, `docs/agents.md`, "A failed turn") ends nothing:
  the composer stays and the state line above its field says it once (`Claude's login expired:
  sign in again (run claude and /login)`), fading in, and out once a turn runs again. Selecting
  a child shows its conversation read-only;
- the runs of the agents (`docs/tools.md`, "Tasks and runs"): the rail's **Runs** section lists
  the **task** runs of the agent shown (the root by default, the child once the user opens it from
  the Agents list; a run belongs to the agent that started it), then those of the agents under it,
  its children and the sessions it leads at any depth, each row naming whose it is (the child's or
  the led session's title, #1887), on any machine: those of a session it leads or a child it
  launched on another machine are read there, as that session's own page reads them, with the
  same rows and drawer (its Stop and Restart asked of that machine), and a machine that is off
  keeps its last known runs, their row saying `server · offline since 22:14` after the title
  (#1907), read from that session's ghost when the page opens while the machine is off, their
  Stop and Restart held (faded, no click reaches them) until it is back and the live runs replace
  them (#1974); and the tasks the user ran in the
  session's place, whichever agent is shown (it is not called "Commands", which
  are the project's `/name` instructions), running first, each with its line, who started it (the
  agent, and the task), how long, its last output line and Stop, then the last five that ended,
  greyed, folded under `N ended` (unfolded by a click, as the Agents' `N ended`), with how they
  ended. A command of a message the user ran (**Run**, below) is listed too,
  as `you`. A one-off line (`run {"line": …}`) is not listed, running or ended: its card in the
  conversation is where it is seen, and the section folds away when there is no task run and the
  project has no task. Its title holds **Run a task**, which opens the list of the project's tasks;
  picking one runs it as the user, in the session's workspace (or the project folder), without the
  gate (`task.run`), and its row unfolds into the section. A child
  with task runs still going says so on its row in the Agents list (`2 runs`), and a click opens
  that child with its Runs section; a click on a run opens its drawer (the same on the project
  page, where each place lists the task runs going on in it): its command, its
  task, where it runs, who started it (a link to the agent in its session), since when or how it
  ended, its output, live and following its end, Copy, Restart (the daemon's `run.restart`: it
  stops the command if it runs and starts the same line again in the same place; the drawer, and
  the modal if it is open, keep the old command drawn, Stop and Restart faded, until the new run's
  row and output arrive and replace it in place; a refusal is one toast) and Stop while it runs; who started it is cut to two lines there; its
  **Open** button opens the same command in a large modal over the window (the rest darkened; a
  click outside, `Escape` or its close button close it and leave the drawer as it was): the
  header with Restart and Stop, the facts on one or two lines, and the output taking all the
  height left, following its end; `Escape` closes the drawer,
  and the conversation's line for that run opens the same drawer. A
  project, and a session, with a command running show a small icon in the left tree, so that no
  server is forgotten. The conversation draws a run as one line, its ANSI colours turned into the
  palette's in the panel (the stored output keeps the program's bytes, masked); a call that came
  back through an approval is the same line with "allowed by you", never the daemon's raw text;
- **Run on a shell block** (#2140, #2445): a fenced block of an agent's message whose language is a shell
  (`sh`, `bash`, `zsh`, `fish`, `ksh`, `shell`) has **Copy, then Run** at its right, two icons with
  their tooltips. There is no dialog: the commands are read in the message, and one click is the go
  for the whole block. Run's tooltip says where: `Run in ~/work/app/apps/api`, `Run on server, in …`
  when it is not this machine. It is asked of the machine of the conversation once, when the reply
  has ended (a command still arriving may be cut) and the block is drawn (`run.check`). What cannot
  run has its Run dimmed, with the reason in the tooltip (a folder that is not there, a character
  that does not show, a machine whose Flottille is older); it is asked again when the pointer comes
  back to it.
  - **The result is in the block.** A foot unfolds under the code: a spinner, `2 of 3 · <the
    command> · 1.2s`, and what it writes under it as it comes, its last 20 lines, at a bounded
    height that scrolls and follows its end; a click on the line folds it. It ends as `Done · 3
    commands · 0.4s`, `Failed · <the command> · exit 1 · …` or `Stopped · …` (a quiet square). With
    no output it is its line alone. While it runs, Run is Stop and the commands not started are
    dimmed; they stay so after a failure or a stop. Then it is Run again. One click of a double one
    counts, and Stop or Run again does nothing for the first 600 ms after a start or an end.
  - A block given to a shell is one command, which ends by the shell's own rules (`docs/tools.md`).
    What needs one in a block marked `fish`, `zsh` or `ksh` cannot run, and says so.
  - What runs is the code the Markdown parser reads in the block, the one drawn.
  - **A block finds its last run again**, folded, after the page is left, the window closed or the
    daemon restarted, in another window too: the daemon keeps the block's name with the run.
  - When the place changed between what Run said and the click, nothing runs and the foot says so;
    Run then says the new place.
  - It is a run of the conversation's agent, on its machine, started by the user (`docs/tools.md`,
    "Tasks and runs"): a row in the Runs and a drawer, whole. Its end is a toast only when its block
    is not in sight.
  - Copy, Run and the foot are stops of the Tab key; the foot is a button that says whether it is
    open.
  - One written in a quote, or on the line of its list item's marker, has Copy alone. So has every
    block on the phone: the command would act on the machine of the session, which is not the screen
    in hand;
- **a dialog opens over the page it is asked from**, whichever page that is (#1018): the window
  never goes to a page only to open a dialog there. An agent's request for a vault entry, **New
  entry**, an agent's request to write a connection, **Edit** or **Review**, a project's
  Tracker or Vault tab, and the pages of Settings all open the same dialogs (the vault's entry,
  a connection's server and its review), and the user is on the page they were on when the dialog
  closes, the session, its conversation and the request they were answering as they were. One
  host of dialogs in the shell draws them above the page, each the kit's modal over its own
  scrim, in the order they were opened: a dialog that opens another (the request's dialog, then
  the vault's form for the entry it names) has it stacked over it, Escape and Cancel close the
  one on top and the focus returns to the one below, which reads again what changed (the request
  reads itself again once the entry is saved). When the last one closes, by Escape, Cancel or its
  action, the focus goes back to what had it before it was opened (the composer, its caret where it
  was), else to the window, so that the keyboard works at once. A page that really is a destination (a project's
  settings from "Set up Jira API access", Settings from a notice) is a navigation, and opens no
  dialog;
- narrow and portrait windows: the rail becomes a drawer under 1,240 px, the pages have narrow sides
  under 860 px, and the list at the left closes to its faces under 760 px.
- a history of the pages shown (project pages, sessions with the agent shown in them, settings),
  as a browser keeps one: it lives as long as the window and is not stored. The mouse's back and
  forward buttons and `Alt+Left` / `Alt+Right` move in it; an open list, modal or drawer takes
  the button first and closes; a page that no longer exists is skipped. A session of a bot's has its bot's page just before it,
  over which it opens (`bots.md`, "The sessions it launches").
- **what survives a close of the window** (#1070): the draft of each composer, what the
  sidebar has folded and whether it is closed to its faces, all kept by the daemon (`draft.*` and `window.*`, `docs/protocol.md`, "The
  draft and window methods"), so that they survive the window, a restart of the daemon and are the
  same in every window of the machine. A draft is the text a session's composer or a project's
  new session holds and did not send, with its pictures (the picture strip and the markers'
  chips; a large pasted text and an attached file are not kept): the window writes it 500 ms after
  the last change, at once when the message is sent, which forgets it, as emptying the composer
  does, and when the program ends however it ends (the window closed, the desktop's quit, a
  signal); it reads it when the composer is made, which takes it only if the user has not typed
  meanwhile (what they typed is then written over it), and without taking the focus. What the
  daemon did not answer is asked again, later (a wait that doubles up to 30 s): a write the daemon
  did not take is not taken as kept, a read it did not answer is not taken as "no draft", so that
  nothing is written over a draft the window never saw, and the text typed before the read
  answered is written once it does, or at the close once the daemon answers a read of its own.
  A draft of another machine's session or project is kept by this machine's daemon too, under that
  machine's name (never sent to it, and never the draft of this machine's project of the same
  name).
  The row of a session says its pencil as soon as the window opens (`draft.list`), without its
  page being opened. A session that is forgotten and a
  project that is removed take their drafts with them; the pictures are files of the daemon's
  state folder (mode 0700) that go with the draft. A draft is the user's own words: never given to
  an agent, never logged, in no event, and drawn nowhere but in its composer. The sidebar keeps
  which projects, which leads (the chevron of a pilot's row) and whether the "Ended" group are
  unfolded or folded; read before the first snapshot, so that the tree is made as it was left:
  **nothing animates at opening**, and every fold or unfold afterwards is animated as always. A
  project or a lead that no longer exists is forgotten.

Motion: **everything that moves is animated**, with the grammar of `reference/gpui.md` (ease-out
cubic, the durations of the kit's `src/motion.rs`, `gpui-design-system`: hover 140 ms, press 90 ms,
an entrance 240 ms, a fold or a state 280 ms; reduced motion honoured). Hover and press on every
interactive element; a state that changes (selected, chosen, focused, open); an element or a block
that appears or leaves, with the gap around it; a row inserted into, removed from or moved in a
list; a fold; a panel or a menu that opens or closes; a page and its sections, one after the other
(at most eight waits, whatever the length). At rest nothing moves and nothing is redrawn. An issue
about the window without its animations is incomplete.

Colours: the user chooses them in Settings, General, Appearance, and the daemon keeps the choice
(`appearance.toml`, `docs/protocol.md`) for every window and a restart: **Omarchy**, the current
Omarchy theme's colours followed live, or **Flottille**, Flottille's own palette, **Light** or
**Dark**, even on an Omarchy desktop. Until the user chooses, Omarchy when an Omarchy theme is
found, Flottille Dark otherwise; Omarchy chosen and no theme that can be used, Flottille in its
shade. A change applies at once: the colours cross-fade, as when the Omarchy theme changes. The
daemon owns the choice and the window cannot ask it before its first frame, so the window keeps a
copy of its own, `window-appearance.json` in its state folder, in the words of `appearance.show`
(`theme`, `shade`): written when the user chooses and when the daemon says what it keeps, read
before anything is drawn. The first frame is in the chosen theme (Omarchy's read from the desktop
at that moment, the copy holds the choice, not the colours), the daemon's answer only confirms it,
and nothing switches at start-up when the choice did not change; a choice made from another
client changes it with the usual cross-fade. With no copy, or one that cannot be read, the window
draws in the default above, as it always did. The
light palette has the dark one's roles, its surfaces a step toward the ink from a near-white page
(never white cards), every text at WCAG AA on each surface it is drawn on. **The orange is what the
user presses (the main button) and what waits for them, and nothing else**: a link and a match are in
the text's ink, and by day the orange is a fill only, its words in the text's ink. Only the keys of a theme file that name a colour are read: another string (`mode = "light"`, a name) is ignored, a colour key with a value that is not a colour refuses the theme. A light theme
gets a light palette: the body and the bars are shaded toward the foreground (below the background in lightness), and
the cards toward it too, never to white.
Shapes, type and motion do not change with the theme: Figtree for every text, DM Mono for code,
paths and counts. The values of the look are in one file, `crates/flottille-window/src/design.rs`
(`reference/gpui.md`, "The look"). A state is drawn the same
everywhere, by shape as well as colour.

Rules from `reference/gpui.md` apply from day one: a view per moving part, the reply field in its
own view, the growing conversation as a list that does not rebuild what did not change.

## 11. Desktop integration

**Flottille sends the desktop's own notifications**, generic, through the freedesktop
Notifications specification (`org.freedesktop.Notifications` on the session bus), which every
Linux desktop's notification server answers; nothing in it is specific to one desktop. The
daemon sends them, with a D-Bus library (`zbus`, never `notify-send`), so that they come when the
window is closed.

- **What rings.** Each new notification of the centre (§10) whose settings say it rings. The user
  chooses, by kind, **Ring** (the desktop and the sound), **No ring** (seen where it waits; `centre` in
  the settings, `centre only` on the command line) or **Off** (not even kept), kinds being request, question, vault entry, report, failure,
  pull request, ticket, paused, routine and incident; a project may have its own level for a kind, which wins
  over the general one. A request, a question and a vault entry need the user, so they cannot be
  Off, only lowered to No ring. Without a choice, the requests, the questions, the failures, a bot's messages and
  the ends of the user's own sessions ring and the rest stays in the centre. **The end of a session**
  the user launched is said once: its report, or, when it ended its turn with none, that it is done
  (`agent.done`, `docs/events.md`), once nothing of it goes on (no agent, command, question nor
  message queued) and unless its page is in front of them, on whichever machine. A session a bot
  leads tells its bot, which writes to the user. **Quiet hours** (a range
  that may cross midnight, and the days it holds on) and **Do not disturb** (until turned off, for
  an hour, until tomorrow morning, or until the morning of a day) silence every ring, never the centre: what came meanwhile is
  there, and the first ring after says `N new while quiet` (counted in the store, kept across a
  restart of the daemon). The phone's push (`docs/remote.md`,
  "Notifications") reads the same: what does not ring here is not told to the phone. The choices
  are in `notifications.toml`
  of the configuration folder, read at every ring, so a file edited by hand is followed; no tool of
  an agent reaches them. The rule is one function of the daemon (`rings.rs`), the settings its
  input (`notifications.settings`, `notifications.set_settings`, `flottille notifications
  settings`).
- **On which machine.** What rings, rings on the machine the user is at, whichever machine it comes
  from (#2332, "Machines are one"), by the code that rings there for its own: its window's toast or
  its desktop's notification, its sound, its picture and its actions, answered on the machine it
  comes from; its title names that machine (`Put this work online? · server`), but a bot's
  message, titled by the bot. The user is at the machine whose window had the last input, however
  long ago and across a restart (when a window took the focus where none was ever known; `remote.md`,
  "Notifications"; a viewer is not counted). When no machine is known, or nothing there can show it
  within 3 seconds (no notification server, a machine off or that hangs, a Flottille of before), it
  rings on every machine linked, this one included, each apart, and what is answered or read on one
  leaves the others. The machine it comes from alone judges that it rings (its kind, its project, a
  page in sight); where it rings gives its quiet hours and Do not disturb (what they hold is counted
  there) and its sound. A machine that goes off has its notifications taken off the others' screens,
  where nothing would answer them. Once two machines are linked again, whichever stopped, what was
  on a screen and still waits is shown there again, with no sound; a daemon that was killed closes
  what it left on its desktop, and shows its own again so. What says that an answer was refused
  stays, and a click on it opens its page after a restart too. Inside the quiet hours that waits until
  they end. A ring that never reached a machine, cut on its way or its machine off when it came,
  rings there as new once it is back, if it needs the user (a request, a question, a vault ask),
  still waits, and the user is there or it is on no screen, one sound for all; what waits for no
  answer is counted in a line of the next ring there (`3 new while away`);
  one refused, its notification server not up yet, is said again 8 times over two minutes, then at
  the user's next input there or the next link. An outside service's incident, which
  each machine reads by itself, is on a screen once.
- **Where it rings.** The window tells the daemon its presence (`presence.set`: focused or not,
  and the session its page shows), on a connection it keeps open, so that a window that closes or
  dies is no longer there; it is the presence the remote design uses (`remote.md`,
  "Notifications"), seen from this machine. It says that it is focused once it follows the events:
  what rings while it opens is the desktop's, never a toast nobody draws. **Window focused**: no system notification; the window
  draws a toast of the kit at the top, with the same title and text, the bot's face when it speaks for
  one, and the same buttons
  (below): **No** (quiet) and the action (primary) of a request, in the words of its card, each choice of a question; what
  is written, is in the page: a click opens the session; it folds away after a few seconds unless the pointer or the keyboard is on
  it (a request's and a question's stay until they are answered), and at once when the notification is
  answered or read. A window that lost the focus before the toast came tells the daemon
  (`notifications.unshown`), and the desktop shows it instead. Nothing at all, not even a sound,
  for the session whose page is open, nor for the bot whose page is under it (`bots.md`, "The sessions it
  launches"): it is in sight, on whichever of the user's machines the
  session and the window are (`remote.md`, `in_front`). In sight means somebody is there: a window
  of that machine had an input (a key, a click, the wheel) in the last two minutes, the bound after
  which the phone is told too. Past them, what comes is unread, rings and reaches the phone; the
  first input puts the page in front again, and what arrived on it meanwhile is read, as when it is
  opened: its toast folds away, the desktop's and the phone's notifications go. **Window not focused, minimised or closed**: the system
  notification. The window says its presence again every 30 seconds: a focus not said again for 75
  seconds (a window that hangs) counts as away.
- **Sound.** Each notification that rings plays, unless the sound is off (for all, or for its
  kind), a short sound at the volume the user set (0 to 100), in the window or out of it, once
  for a notification. Each kind rings with a default sound of its own, so that one hears what came
  without looking: *message* for a bot's message, *question* for a question, *double-tap* for a
  request, *ping* for a vault ask, *complete* for a report, *error* for a failure and an incident,
  *marimba* for a routine, *chime* for a pull request, *soft* for a ticket, *warning* for a pause
  and what the daemon says, *message* for any other. Or they choose one sound for every kind: any of
  the 24, **The desktop's own** (not offered in the window, where only a command line sets it) or
  **None** (seen, not heard). A kind, or a bot's message, may have one sound of its own in place of
  the default. The 24 are chosen by the maintainer and set to one loudness (the loudest 200 ms of
  each, weighted as in ITU-R BS.1770), so that the volume is the only one: no sound is louder than
  another. What is chosen in the window is heard once, at the volume set, whatever the quiet hours.
  **The desktop's own** is played where the notification
  server says it plays sounds (`sound`): the notification then carries the hint `sound-name:
  message-new-instant`, the desktop's volume and theme are what is heard, and the daemon plays
  nothing; its preview is a `transient` notification. It is taken to last 2 seconds, during which no
  other sound plays, and the window says the desktop's volume in place of its own. Where the desktop
  shows nothing (a window is focused) or plays no sound, the default sound of the kind stands in.
  The choices are in `notification-sounds.toml` of the configuration folder, a file of their own
  written once one is chosen: 0.7.1 refuses the whole of `notifications.toml` for a key it does not
  know. What is chosen for a bot's message alone is there too (`[told]`), for the same reason. A sound a file names and this version does not know (another version's, a family of
  before, or one of the five before the families) is read as the default, and kept; an older
  machine keeps its own sounds, and a name it sends is read here as the default.
  The sounds are the work of others, CC0 or, for nine of them (WoodenBeaver's, changed), CC BY-SA 3.0:
  who made each is in `assets/sounds/README.md`, with the licence beside the files,
  committed under `assets/sounds/`, and the daemon plays them through the sound
  server (PulseAudio's protocol, which PipeWire answers too), never by running `paplay` or `aplay`.
  With a sound of Flottille's the system notification carries no sound hint, so the desktop plays no
  second one. No sound server: the daemon says it once in its log, plays nothing and goes on. One
  client of the sound server serves every sound; a sound that rings while another plays is dropped,
  not queued, and one that does not end within 5 seconds is given up.
  **A bot that tells and asks in one turn is heard once** (#2738): its message (`told`) and its
  question, one after the other in the same turn and within a minute, have the sound of the first
  alone, the second shown as ever (its toast or desktop notification, its row, its card, the unread
  mark) with no sound, in either order, on whichever machine the user is at. The
  bot's machine decides, from the turn (`agent.prompted`) its two events belong to, and says
  `silent` with what it tells the machine that rings. The first counts only if it made a sound:
  with a kind's sound turned off, the quiet hours, Do not disturb or its page in sight, the second
  rings as the settings say. Two messages, a request for approval, a failure and a vault ask ring
  as they do, and so does a question of a later turn or of more than a minute after. A daemon that
  restarts between the two may ring both. The phone's notice says a kind and ids only, and no
  silent one exists: it is told as before.
- **Content.** The title (`Request #3 waits for you`), the project and the session, the excerpt:
  masked with the daemon's secrets too, never a secret. For a request whose call can be said
  whole, the call and why the gate held it instead (`notification::whole`), on lines of their
  own. What is of a bot has its face, with its expression at that moment (or its picture), as the
  notification's picture where the server shows one. A bot's message is titled by the bot, and says the start of the message in a line or two, cut at
  a word with "…": its Markdown reduced to its words (no list marker, no code fence, the
  whitespace folded); no line of a place it does not have. Any other text an agent wrote (a
  question, a report, a routine's summary) is reduced to its words the same way, as the window
  does (`notification::shown`); a request's call is said as it is. **Bold and italics go to a
  server that says `body-markup`**, as the standard has it: `<b>` and `<i>` for those of a bot's
  message, a question and a report, and the rest escaped (`&amp;`, `&lt;`, `&gt;`). Any other
  server is given plain words, nothing escaped, and never a mark of Markdown (`**`). A server that
  says it and draws the tags as text is that server's to correct (#2323). The app name is Flottille,
  its icon and its launcher entry those of `docs/releases.md`, "The launcher entry".
- **What it is, in hints**, for a program that reads them (a server ignores those it does not
  know). Words and numbers only, nothing the body does not say; the rest is read from
  `flottille … --json`:

  | Hint | Type | Says |
  |---|---|---|
  | `x-flottille-kind` | text | `message` (a bot's), else the kind of the notification centre: `request`, `question`, `report`, `failure`… (`notifications.list`) |
  | `x-flottille-session` | text | the id of the session, or of the bot |
  | `x-flottille-bot` | text | the bot's id, when it is a bot's |
  | `x-flottille-machine` | text | the machine it comes from, when it is another; the numbers below are that machine's |
  | `x-flottille-request` | number (`t`) | the request (`approvals --json`, `number`) |
  | `x-flottille-question` | number (`t`) | the question (`agent tree --json`, `questions[].seq`) |
  | `x-flottille-message` | number (`t`) | the event a bot's message is |
  | `x-flottille-expression` | text | the expression of the bot's face then (`bot list --json`, `expression`) |
  | `category` | text | the standard's: `im.received` for a bot's message |
- **What is offered beside Open is decided once**, by the daemon of the machine it comes from
  (`offers`, `docs/protocol.md`, `notifications.list`), and every client draws it as it is: the
  desktop's server, the window's toast, the phone, any other program. A request: Deny, and Allow
  (below). **A question** asked alone, with one choice to make, at most four and none longer than
  24 characters: a button for each, and a written answer; one without choices, a written answer.
  **Only when the notification says it whole**, by the rule of Allow: the question, then a line
  `label: description` for each choice that has one, 720 characters at most, nothing masked and
  nothing lost with its Markdown (a link's address, words struck through, a ticked box). One that
  does not fit, several at once, or one with a choice named as a button of Flottille's
  (`Open`) is only opened. What is cut ends with "…", whatever it is of. **A bot's message**: a reply, which is
  a message sent to it as from its composer, and reads it. An answer goes through `agent.answer`,
  a reply through `bot.send`, as the window's, and is never in a log.
- **Actions**, where the server supports them (the `actions` capability): a button for each
  answer offered, done as the window would, through the same methods, on the machine it comes from.
  The user's own words are taken where the server says `inline-reply` (the action `inline-reply`,
  the signal `NotificationReplied`, the hint `x-kde-reply-placeholder-text`). Every notification's
  default action opens its session or its bot's page (`flottille open <id>`: the open window comes forward on
  it, or the window starts there), in the window of the machine it is clicked on. **Allow only on what is read whole**: what the user allows is what they
  read, so Allow is offered, on the desktop and in the toast, only when the notification says the
  whole call and every reason the gate held it for, uncut: a run line, a read of a path or of a
  URL, with no other argument, one line of at most 120 characters, at most three reasons (the
  judge's sentence among them) of at most 200 characters each, nothing masked or cut in what is
  shown. A write (whose content is not shown), a connection's call, an action said in words, a
  base or forwarded request get Deny and Open only; the window's card says the rest. Nor is Allow,
  a choice or a written answer offered on the desktop where a confined command may reach the session bus (no private mount
  namespace, or the bus found at the start replaced: `docs/vault.md`, "The gaps"). Only what a
  notification offered is done, and only when the server that showed it says it: a server that
  takes the name later numbers its own from 1 again, and a program that only says the signal is
  not heard. An answer the daemon refuses (decided or answered meanwhile, its machine off) is said in its log and in a
  notification of its own, with what the user had written (500 characters at most, never in the
  log), whose click opens the page. When another machine answered nothing, it says that the answer
  may not have been taken; words to a bot are first sent once more, under the same delivery, which
  is taken once. Every call on the bus is given 5 seconds: a bus or a server that hangs
  holds nothing up.
- **Withdrawn when resolved.** A notification answered or read elsewhere (`notifications.changed`)
  has its desktop notification closed (`CloseNotification`), on whichever machines show it; one desktop notification stands for
  one notification, never stacked.
- **No bus, no server.** The daemon says it once in its log, keeps the reason for Settings ("This
  desktop shows no notifications": `notifications.status`) and goes on; the window's toast and the
  sound still tell the user.
- **Other platforms.** macOS has no sender yet: Settings says why nothing is shown, and the window's
  toast still tells the user; nor are the sounds played there. The sender is one module
  (`system_notifications.rs`), so that another platform's can sit beside Linux's.

The rest of the desktop is the command line only: `flottille status --json` (counts of agents
running, waiting for the user, failed), `flottille watch` (events), `flottille open <id>`
(focus the window on a bot or a session). Nothing of any desktop lives in this repository, but the generic XDG
entry that puts Flottille in an application launcher with its icon (`docs/releases.md`, "The
launcher entry"), and the one window a second `flottille window` brings to the front.

## 12. Later: remote

Designed for, not built before the milestone "Remote": the user's machines and devices, members
of their own hub (the signed member list, pair mode, presence, and the links' packets, which it
forwards between members and can neither read nor change), linked by their own keys over an
end-to-end encrypted transport through that hub, so that only the hub needs to be reachable (no
NAT traversal, no relay of anyone else's), each with a
role (`runner`, `controller`, `viewer`); sessions started on another machine through the same
`agent_launch`, the code sent over Flottille's own link and the new commits brought back, with the
tree spanning machines through deliveries; a native Android app, tunnels to a run's port, and
sharing vault entries and remote connections. The design is [`remote.md`](remote.md), which
opens with its rule, non-negotiable ("Machines are one", #1517): no distinction between the
user's machines, every action running on its target's machine through the code it runs through
locally, the caller a full stand-in there.

## 13. Milestones

The plan is cut into GitHub milestones; each ends on something the user can use.

1. **Usable from the CLI**: projects, multi-repository workspaces with their setup, Claude agents in
   bare mode over ACP, the generic tools, the gate with approvals, the tree with deliveries,
   reports and waking, the pilot door, the CLI and events. Accepted when the user runs a real
   piece of work on a multi-repository project from a terminal: a lead launches two workers in
   their own workspaces, one hits an approval, one gets stuck or fails, the lead is told each
   time without anyone polling, and the user follows every agent and answers what reaches them
   (the root's messages and the requests forwarded up to it) from the CLI.
2. **The window**: the same piece of work followed and answered in the window.
3. **More agents**: Codex and OpenCode in bare mode.
4. **Forges and tickets**: GitHub and Bitbucket (pull requests, checks, pipelines),
   issue trackers (GitHub issues, Jira), linked to workspaces; commands (open the pull
   requests of a workspace, merge a stack in dependency order, close a workspace). Reading a workspace's GitHub pull requests and checks is in
   [`forges.md`](forges.md), and its ticket (a GitHub issue or a Jira work item) in
   [`tickets.md`](tickets.md); every pull request and ticket of a project, kept up to date by the
   daemon, in [`items.md`](items.md).
5. **Remote**: network transport, phone, other machines.

Flottille's own features beyond its core (the Auto judge, the compaction, the agent's own handoff
included, built in today (§7.1, §5.8), later review and a handbook) are proposed to become extensions, declared and turned on by the user: a proposal,
nothing built, in [`extensions.md`](extensions.md).
The memory of the work (what was done in a project, when and why), part of the core and not an
extension, is proposed in [`memory.md`](memory.md).

## 14. Defaults taken, to confirm

- A pilot's summary and the sessions it leads (#1452, #1610): a red check is a led session's pull
  request whose checks failed, or the last run its tree followed when it ended red (anything but
  a success, a skip or a stop, as a pull request's check: a cancelled GitHub run is red, a
  stopped Bitbucket one is not), as its tree's line says them (#1494); the next run it follows
  that ends, or that `follow_run` finds over already, takes that run's place, so a green one
  clears it, and nothing else does. A session it leads in another project sits among that
  project's rows, is counted in neither and has no row among its pilot's Agents. The summary shows
  only once it leads a session; a launch held for the user before that is said by its card and by
  the row's mark.
- Ending a launch of another machine from this window (closed through this
  machine's daemon, kept while that machine is off) waits for the row menu of the panel (#1536):
  opened in its launcher's page, Stop stops it on its machine. The "Keep it for me" of a
  led session is in its page's rail menu until that row menu comes (#1536). A child an agent of
  another machine launched here leaves the sidebar once its launcher's session is a row of the
  window (`launched_from.session`), and is a row of its launcher's panel, under that agent
  (`launched_from.agent`), as on its launcher's machine.
- What an agent launched lives in its launcher's Agents panel (#1537). The daemon's lists keep a
  led session among the roots of `agent.list` and of the light list another machine reads
  (`remote.sessions`): its ghost is kept from them, so the sidebar's "user's sessions only" is the
  window's choice of rows, and `agent.trees` alone leaves it out (its launcher's tree holds it). A
  lasting launch's line 2 says its place, not yet its ticket's key (#1513). The note "Its launcher
  answers at the end of its turn; you can answer here too." is said in the bar under the
  conversation, not on the question's card. A launch on another machine is a row of its launcher's
  panel but its own launches there are not drawn under it yet: its page, opened on its machine,
  shows them. The words a led row said of what it waits for (`needs you: a permission`) and its
  failing pull request are no longer drawn: its mark and line 2 say it, as any row's.
- Two machines that dialled each other at once let the link they do not keep go rather than cut
  it (#1491, `docs/remote.md`): it stays open a second at the least (GRACE), so that what the
  other sent on it before it chose too is turned away or served, and ten at the most, while a
  request and its answer are under way on it. A request turned away there waits ten seconds at
  the most for the link kept before it fails.

- A request a led session makes of the user (a call held, a connection, a vault entry) is told to
  its pilot, which does not answer it: the user still does (#1305). It is said in the wake of the
  turn that made it, not in a wake of its own (a wake costs the pilot a turn, and the turn's end
  comes anyway), and the user's answer waits for the pilot's next wake. A request the session's
  children forward while it is at rest is said in the wake of its next turn (#1470).

- An agent's proposed edit of a vault entry (`docs/vault.md`, "Proposing an edit of an entry"):
  a second one for the entry while one waits is refused rather than joined (it would hide what
  the first said), any save of the entry answers it as saved, and Accept has no command of its
  own (Dismiss of an asked entry has none either).
- Data in XDG folders; workspaces under the data folder unless the project says otherwise.
- Children cap 12 per project, no depth, quiet interval 20 min.
- Claude reached through Flottille's own bridge; `claude` checked at a pinned version, another one
  only warned about.
- A session the user starts starts in the mode the user chose for new sessions on that machine
  (Auto until they choose) unless the user chose its mode in the composer that
  starts it, which is back on that default after each start, and a tree has one mode, its root's, read at
  each call; Auto without a judge asks the user as Ask does. Only the user chooses Full, at a
  session's start or later; a session an agent starts takes its launcher's mode, Full included. A user who never chose a judge gets the smallest model
  of the first provider installed and signed in, among those listed (Claude's `haiku`); one that is
  not listed gets nothing picked.
- One judge process per judgement, stopped after it, rather than one kept warm: nothing of a
  judgement is kept for the next, and no process waits idle on the user's quota.
- A judge silent for 30 seconds, or whose answer is not the JSON verdict, asks the user.
- Commits and pushes are calls to judge; a forced push, even with a lease, and a rewrite of
  history on a remote are base.
- Routines (§5.10): read only by default; a run missed while the daemon was off runs within 12
  hours of its time; the schedule is read in the machine's time zone unless the routine names
  one; a spent quota delays a run only when its reset is known (an unknown reset starts it, and
  its session then waits as any session); a routine's name is unique among all routines. An event
  beyond `at_most_once` is let go rather than kept for the next day or hour; `not_before` holds
  only the events that come earlier in the day than its hour; a routine's first read of the
  workflow runs is no event; at most four runs of a routine an hour; a review asked of a team is
  not the user's, and Bitbucket's reviews asked are not read (its reviewers are named by display
  name, not an account); an event routine's runs are not given a `missed_hours` (an event
  held across a restart runs at its hour, however late the daemon starts).

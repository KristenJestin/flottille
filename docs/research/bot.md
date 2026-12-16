# Bots: someone the user talks to, who manages and can do everything

Research for #1895, milestone `v0.7 - Bot`. **No code in it.** It is the design to agree on before
any code: what the maintainer decided, what Flottille already has that a bot is made of, what is
new, and a first slice cut into small tickets. What is not one of the maintainer's decisions is a
**proposal**, numbered **P1** to **P16** in "Proposals" so that an answer can name it, and marked
**(P<n>)** where the text says it. Nothing here is decided by this note.

The products cited are public ones, from the references research done for this note (public
documentation read on 2026-12-16, nothing installed or tested).

## In short

- **A bot is someone the user talks to, who manages, and who can do everything**, as a lead does
  for the user: it splits the work, launches sessions, checks, and reports back. It uses the
  existing sessions as its means.
- **It is not a session.** It is its own object: an identity, a role, a scope, a look, a notebook
  and a conversation, running an agent process. It is the parent of no session. It has a
  session's tools, under its own mode (Ask, Auto, Full), and one-shot helpers of its own.
- **It is woken by the user's messages and by the sessions it launched** (when one ends its work,
  asks a question or fails). Those sessions are root sessions, the user's own, in the sidebar, and
  they do not close when the bot stops. Other sessions of its scope never wake it; it reads them
  and acts on them when it wants. Sessions know nothing of any bot. No timed wake, no triage.
- **Its scope is a free list of projects, or all, and the scope is its leave.** The gate's requests
  stay the user's.
- **What it may do alone is written in its role**, as text: a "solo" role that picks the work and
  merges, a "team" role that waits for the user's tickets, a visual check and a review. Flottille
  gives the means; the role decides.
- **The user knows what it does without asking**: its page shows the sessions it launched that are
  still open and its routines, from what Flottille already knows; the decisions waiting for the
  user are the bot's own question cards, shown apart and notified on the phone.
- **Its notebook is its own free-text working state**, kept by Flottille and given back to it after
  a compaction or a restart, which is what makes compaction invisible.
- **Several bots**, a generalist proposed at creation and specialists by role if the user wants,
  each with its memory, its look, its page in the sidebar's "Bots" section.
- **First slice**: eleven small tickets, each usable on its own, at the end.

## Decided (maintainer)

The maintainer's list of decisions, as validated on 2026-12-16:

1. **The bot's page follows variant A of the prototype**: a "Bots" section in the sidebar, above
   the projects; the default bot opens at start; its page is its conversation and a rail.
2. **There are several bots**, each with its role and its own rule for disturbing the user.
3. **Pinning is an option of any session.**
4. **A bot covers a list of projects, or all.**
5. **A bot's look is the user's to set**: a colour, an icon of the kit, or their own PNG picture.
6. **A bot works on root sessions, not on their sub-agents.** It has its own small helpers for
   one-shot tasks.
7. **A bot can do everything in its scope.** The user has nothing to hand it and nothing to manage.
8. **Several bots may act on the same session.**
9. **The scope is the leave.** The gate's requests stay the user's.
10. **The sessions a bot launches are the user's.** The principle: **"the system must let me never
    read them, and the bot must be able to do everything."**
11. **The bot has a session's tools**: files, commands.
12. **No wake at a fixed interval.**
13. **If there is any sorting, the user must see it.**
14. **A session knows nothing of a bot above it.** Nothing is coupled, and a bot can be made at any
    time.
15. **A bot is someone the user talks to, who manages, and who can do everything**, as the lead
    does for the user. It uses the existing sessions as a means.
16. **A bot is not a real session on the back side.**
17. **A bot is the parent of no session.**
18. **Compaction is invisible**: the user almost never sees it. Memory must be excellent.
19. **The tool stays generic.** It allows a personal way of working (the bot picks, merges, the user
    tests once deployed) as well as a team's (the user picks the tickets, validates the visual
    result, the team reviews, the user authorises the merge), with nothing specific to anyone.
20. **What wakes the bot: the sessions it launched** (an end, a question, a failure). It is no
    parent link: they stay the user's and do not close with it. The other sessions of its scope
    never wake it, but it can look at them.
21. **The scope is free** (a list of projects, or all). At creation, a generalist is proposed, plus
    specialists by role if the user wants. **Each bot has its own memory.**
22. **What it does alone is written in its role, as text.** The usual mode (Ask, Auto, Full)
    applies to the bot.
23. **A bot can have routines**: the existing Routines, nothing remade.
24. **Compaction is Flottille's own business**: it must be invisible, wherever the recipe comes
    from.
25. **The notebook is the bot's tool.** The user does not look after it.

**Rejected**: a single bot; one pilot per session, "Give to", detach; the bot following sessions
(it would miss some); a wake every N minutes; a bot without tools; and, from earlier versions of
this note, every root session of the scope reporting to the bot, a cheap triage of those reports,
and variants B (a switcher on a home page), C (a bot as a pinned session alone) and D (an inbox
first) of the prototype.

**Still open**: a notion of task for the bot (the maintainer: "maybe that is where we want to take
it"; see "Later").

## What exists and is reused

| A bot needs | What Flottille has today | Where |
|---|---|---|
| An agent process, bare, under the gate | The runner of every agent: ACP, bare mode, Flottille's tools only, the gate on every call | `docs/design.md` §4; `crates/flottille/src/acp.rs`, `gate.rs` |
| A session's tools | `fs_read`, `fs_list`, `search`, `fs_write`, `fs_edit`, `run`, `workspace`, `tickets`, `forge`, `web`, `ask`, `memory` | `docs/tools.md`; `docs/design.md` §4.3 |
| To launch a session that tells it when it is done | `agent_launch {kind: "led", …}`: a root session of the project, the user's to talk to, which asks its pilot its questions and wakes it at its turn ends | `docs/tools.md`, "Sessions an agent starts"; `crates/flottille/src/launches.rs` |
| To read and act on a session | `session_read`, `session_send`, `agent_stop`, by id or title, across projects with `project` | `docs/tools.md`, "Sessions that read each other", "Sessions that talk to each other", "Ending another session" |
| A short helper | A one-shot agent with worker tools that ends with `report`, as an extension's agents are | `docs/extensions.md`, "Agents an extension launches" |
| To ask the user | `ask`: the ask card, the inbox, the phone's notification, `agent.answer` | `docs/tools.md`, "Answering an ask"; `docs/remote.md`, "Notifications" |
| To show a result | A picture in its message (`![alt](path)`), `show_link`, a browser connection's screenshot | `docs/tools.md`, "A picture in the message", "Showing a link"; `docs/extensions.md`, "Connections" |
| To wait on a pull request or a ticket | `forge subscribe` (`checks`, `review`, `approved`, `merged`), `tickets subscribe` | `docs/design.md` §5.6; `docs/forges.md` |
| To merge | `forge` merge, judged as a write | `docs/tools.md`, "The forge" |
| Work that starts by itself | Routines | `docs/design.md` §5.10 |
| The gate's requests reaching the user anywhere | The request's card with the whole call; the phone's notification with Allow and Deny | `docs/design.md` §10; `docs/remote.md`, "Notifications" |
| A long life | Compaction (the compactor or the agent's own handoff), restarts that resume, `<flottille_state>` | `docs/design.md` §5.5, §5.8; `crates/flottille/src/compaction.rs` |
| Memory | `memory {note, recall, show, types}`, the digest at the start, global entries in the hub | `docs/memory.md` |
| Instructions | A role is a template of `crates/flottille/roles/`; the instructions are built once, a cache boundary between the shared part and the agent's own | `crates/flottille/src/roles.rs`; `docs/design.md` §8 |
| Other machines | `agent_launch` with `machine`; every tree tool reaches a session of another machine | `docs/remote.md`, "Machines are one" |

The pilot door (`flottille mcp`, `crates/flottille/src/pilot.rs`) is how an agent **outside**
Flottille drives it today. A bot is the same job done **inside**: in bare mode, under the gate,
woken by deliveries instead of polling. The pilot door stays as it is.

## What a bot is

**Its own object, not a session** (decisions 15 to 17). A bot is kept in a table of its own
(`bots`, P1): its name, its role text, its scope, its look, its mode, its notebook, its default
models, its home place and its machine. Its conversation is stored as a session's events are, so
the window draws it with the conversation the session page already has, but it has **no row in any
project's tree**: it is not in a project's sidebar list, it counts in no children cap, it is
nobody's parent and nobody's child, and the inactivity sweep never looks at it.

**It runs an agent process** through the same runner as every agent (decision 11): bare mode,
Flottille's tools only, every call through the gate, in the mode the user sets on the bot (Ask,
Auto or Full, decision 22). Its process is started when it has something to answer, and released
when it is at rest, as an idle session's is.

**Its place.** Its files and commands need a folder: the bot works in the main checkout of a
project of its scope, its **home project**, which the user picks at creation, with no worktree made
(P2). A place in no project, with no folder, is for later.

**Its tools** (decision 11) are a root session's, with three differences (P3):

- `session_read`, `session_send` and `agent_stop` reach every root session of its scope, whoever
  opened it, with no leave of its own (decision 9): the scope is the leave;
- a read of its scope's sessions, `sessions`, lists the root sessions of its scope with their
  states, their places, their pull requests and tickets, what `agent.list` gives the window today;
- `agent_launch` starts a session the user owns and the bot hears from ("What wakes it"), and
  `helper` starts a one-shot helper ("Helpers").

**It works on root sessions only** (decision 6): `session_read`, `session_send` and `agent_stop`
refuse a child of another session today, and keep refusing it.

**Its look** (decision 5): a colour, an icon of the kit's set, or a picture of the user's (PNG),
stored small by Flottille and never sent to an agent (P4). It marks the bot's row, its messages and
its cards.

**Pinning** (decision 3) is an option of any session ("Stays open: never closed for inactivity",
`agent.pin`, P5). A bot is not a session and needs none: nothing closes it but the user.

## What wakes it

Decision 20, and nothing else (decisions 12, 14):

| Wakes the bot | How |
|---|---|
| **The user's message** | Its conversation's composer, on any client. |
| **A session it launched ends its work** | The session calls `report`, or ends. |
| **A session it launched asks a question** | Its `ask` goes to the bot. The bot answers it with `session_send`, or asks the user. |
| **A session it launched fails** | An error, its agent down, a quota. |
| **A subscription it made** | `forge subscribe` on a pull request (checks, review, merged), `tickets subscribe` on a ticket: the existing subscriptions, which the bot opens as any agent does. |
| **A run of one of its routines ends** | Its result ("Routines"). |

**Never**: the turn ends of a session it launched (only its end of work, its questions, its
failures); any session it did not launch, whatever its scope; a timer; a gate request (it is the
user's). Sessions know nothing of any bot (decision 14): nothing in a session's tools or prompt
names one.

**Using `led`, and what changes in it** (P6). A session the bot launches is `agent_launch` with
`kind: led`, and the relation that exists today carries most of it: the session is a root of its
project, the user's to talk to, in the sidebar; its questions go to its pilot; its pilot is told of
its end. What changes:

- **Its pilot is a bot**: `led_by` names the bot, not an agent of the tree.
- **It does not end with its pilot**: "The pilot ends" (`docs/tools.md`) does not apply; a bot that
  stops leaves its sessions as they are.
- **It wakes the bot at the end of its work, not at each turn end**: on `report`, on its end, on a
  failure, and on an `ask`. A turn that ends with neither a report nor a question wakes nobody; if
  the session then sits idle for 10 minutes, Flottille reminds it once to end with `report` or
  `ask`, as a child is reminded today, and a second idle turn wakes the bot (`went idle without
  reporting`). The questions and the user's own messages it got meanwhile are said in that wake.
- **No detach and no "Give to"**: the relation is only who hears of its end.
- **What stays**: the user writes to it directly, as to any session (the wake says when a turn
  followed the user's message); "no chain without the user" (a session the bot launched starts one
  of its own only as base); the fifty-message pause between it and the bot without the user.

**Two bots on one session** (decision 8): no lock. Each writes when it wants, the messages queue as
any message does, each delivered between the session's turns under a line naming its sender, and
`session_read` shows each bot the other's messages (today it leaves other agents' messages out:
it gives them, framed as theirs, P7). Only the bot that launched a session is woken by it.

## Scope

A free list of projects, or all (decisions 4, 21), set at creation and on the bot's page.

- **The scope is the leave** (decision 9). Inside it, the bot asks no leave per pair of sessions,
  and a launch or a close in another project of its scope, or a close of a session it did not
  launch, is judged in its mode rather than held for the user every time. Every call is still
  judged in its mode; what the gate holds for the user stays the user's.
- **Outside it, refused before anything is asked** (P8): `refused: kit is not in this bot's scope
  (app, site): the user changes it on the bot's page`.
- **"All"** follows the projects as they are registered.
- **The home project** is always in the scope; its other tools (`tickets`, `forge`, `workspace`)
  take a `project` of its scope (P9), so that it closes a ticket or removes a workspace anywhere it
  works without asking a session to.

**One generalist, specialists by role** (decision 21). The creation screen proposes one bot over
all the projects; the user adds specialists by role if they want (one that reviews, one that
triages the morning's tickets, one that ships), not one bot per project. The references point the
same way: the products cited split their agents by role or by job, rarely by project (a single
Devin or `@Cursor`; Factory's worker, validator and research agents; Grok Bot's chief of staff
above specialists; OpenBot's agents by role), and use the project as a boundary of memory and
rights, not of who one talks to.

## What it may do alone: the role

**Autonomy lives in the role, as text** (decisions 19, 22). Flottille gives the means; the role
says which it uses alone and which it asks for. Every role is the user's to edit; a new bot starts
from the default role, `roles/bot.md` (P10), and the creation screen offers the two examples below
as starting points.

**Example: "solo".**

> You pick the next work from the open tickets, by priority. Launch a session per ticket, check its
> work when it reports (the tests, the diff, the checks), merge once the checks are green, and say
> what you merged. Ask me only when the ticket is unclear or the change touches what the user sees
> in a way the ticket does not say. I test once it is deployed.

**Example: "team".**

> I pick the tickets: work only on those I give you. Launch a session per ticket. When it reports,
> show me the visual result (a screenshot or a preview link) and wait for my word. Open the pull
> request, ask the team's review, and wait for it. When it is approved, ask me before merging.

**The means Flottille gives**, all of which exist:

- **asking the user**: `ask`, its card on the bot's page and a notification on the phone;
- **showing a result**: a picture in its message, a preview link (`show_link`), a screenshot from a
  browser connection;
- **waiting on a review**: `forge subscribe` with `review` and `approved`, which wakes it;
- **merging**: `forge`, judged as a write in its mode.

**Common to every role, fixed by Flottille**: the gate's requests stay the user's (decision 9). A
bot has no `approval_answer` for them and none is added; it presents them, the user answers them
from the card or the notification without opening the session (decision 10).

**What the default role also says**: report in the conversation only what finishes or needs the
user; call a work "done" only on evidence (its checks green, its tests run), as Hermes accepts
"done" only when a pull request's required checks pass (P11); launch a work session for anything
long (code, a ticket, a review), to keep its own context for the user; do small things itself
(read a file, run a check, fix a line); use a helper for a short read.

## Helpers

One-shot helpers of its own (decision 6): a lookup, a summary, reading many files. A helper is an
agent of the bot's, **not a session** (P12): worker tools, read only by default, a cheap model, in
the bot's home place, ended by its `report`, which is the bot's next prompt. It has no row in the
sidebar; the bot's rail shows it while it runs. It counts in the home project's children cap, as
an extension's agents do.

**The model and effort** of what it launches: a default per kind in the bot's settings (work
sessions: the strong model the user picks; helpers: a small one), passed as `model` and `effort`,
which `agent_launch` takes today; the role may refine it; the user's word in the conversation wins.

## How the user knows what it is doing

Without asking it, from what Flottille already knows: no discipline asked of the bot, no typed
entries.

- **Its work**: the sessions it launched that are still open, each with its usual state (in a turn,
  at rest, waiting for its quota, failed) and its pull request or ticket link, as their rows say
  them in the sidebar; and its routines, each with its next run and its last result.
- **Decisions waiting for the user**: the bot's own question cards, the existing `ask`, shown apart
  at the top of its page and notified on the phone.
- **Its conversation**: the bot reports there when something finishes or needs the user, and only
  then. The references agree on this split, state on one side and the conversation kept for
  decisions on the other: one object per piece of work with a typed state (Linear's agent sessions,
  Codex's Triage), and the agent speaking only when something needs the user (Grok Bot "only comes
  back when something needs your approval"; Omnara notifies when the agent needs you).

## The notebook

**The bot's own free-text working state, for itself** (decision 25): what it is doing, which
sessions run and why, what it waits for, its next steps. The user can read it on the bot's page,
and never has to.

- **One text, no types**, written by the bot with a tool (`notebook {read | write}`, P13), at most
  8,000 characters, the cap said in the tool's answer so that the bot prunes it rather than piles
  on.
- **Kept in Flottille's database**, with the bot, not in a file.
- **After the cache boundary**, in the bot's own part of its context, never in the shared part.
- **Given back only at a compaction or a restart**, never rewritten in its context in between: the
  bot's writes go to the store, and its context keeps the copy it was given, so the cache holds.

## Memory

**Each bot has its own memory** (decision 21), and it must be excellent (decision 18). 0.6's memory
(`docs/memory.md`) is the base: entries of a project and global ones, notes filed by the memory
writer, the digest, `recall`. For a bot (P14):

- **its entries are its own**, tagged with the bot and ranged by project, so that it recalls what
  concerns the project it talks about; the global entries (the user's preferences, how they work)
  are read by every bot as by any session; no bot reads another bot's entries;
- **its note cap counts per day**, not per session: today an agent may file at most 20 notes per
  session, and a bot lives for months;
- **its digest is built again at each compaction**, not once at its start.

The notebook is not memory: memory keeps lasting facts (decisions, preferences, what was learned),
the notebook this bot's work in progress.

## Compaction, invisible

Flottille's own (decisions 18, 24). The user almost never sees it, because nothing they said and
nothing that waits can be lost in it (P15):

1. **When the bot is at rest**: between two wakes, never during a turn, while its cache is warm,
   so that the user never waits for it.
2. **Memory first**: a turn of the bot's own, not shown, files what should last (`memory note`)
   and brings its notebook up to date.
3. **A checkpoint with fixed sections**, written from the notebook and Flottille's state: its goal,
   what waits for the user, the work in progress (its open sessions, their states), what is next,
   what is done, decisions taken, constraints, exact names and identifiers, what is not verified.
   No section is left out, and each checkpoint updates the previous one rather than summarising a
   summary.
4. **The user's messages kept word for word**, every one since the bot started, and its last
   turns as they are.
5. **The exact earlier text stays searchable**: the whole conversation is kept in the store, and a
   tool of the bot's searches it (`history {search}`), so that nothing is lost by being left out.
6. The new context: the role, the rules, the tools (cached), then the notebook, the checkpoint and
   the user's messages. The conversation shows nothing but, in its details, a faint line.

## Routines

A bot can own routines (decision 23): the existing Routines, with their schedules, events, modes and
results. A routine it owns runs as every routine does, a new root session of its project; its
result wakes the bot, which acts on it and says in its conversation only what needs the user (P16).
The bot makes and edits them with `routine`, as any root does, through the gate.

## The bot's page

Variant A (decision 1):

- **A "Bots" section heads the sidebar**, above the projects: one row per bot, its look and name,
  a count of its questions waiting, its state (in a turn, at rest, its machine off). "New bot"
  opens the creation dialog: the name, the look, the scope, the home project, the mode, the role
  (the default, the generalist, or one of the examples, to edit). The section folds as the others
  do.
- **The default bot opens at start**; the user marks it from its row's menu. With no bot, the
  window opens as today.
- **The page is its conversation and a rail**: its questions waiting, apart, at the top; its work
  (its open sessions with state and links, its routines, its helpers while they run); its notebook,
  folded; its role, scope, look, mode and models, with Edit.
- Every row, card and section that appears unfolds and fades in, every state that changes moves,
  switching bots cross-fades, as `docs/reference/gpui.md` says, with the kit's components.

**The phone**: the Sessions destination starts with the Bots section and the app opens on the
default bot's page; the notifications are the bot's questions (and the gate's requests, as today).

## The gate's part

- **Every call of the bot is judged in its mode** (Ask, Auto, Full), as any root's.
- **The scope is the leave** (decision 9): inside it, no leave per pair, and launches and closes in
  other projects are judged rather than held every time. Outside it, a refusal first.
- **The gate's requests stay the user's**: the bot answers none, and they reach the user as a card
  and a notification, answered without opening the session (decision 10).
- A session the bot launched starts one of its own only as base, as today.
- A bot's role text cannot change any of this.

## Cost

Counted **per piece of work**, not per turn, since only the end of a session's work wakes the bot.
**Every figure is a guess**: nothing has been measured yet.

- **Wakes per piece of work**: the user's request (1), a question of the session (0 to 2), its
  report (1), the pull request's checks or review (1 or 2), its merge (0 or 1): **about 3 to 6**.
  A session's thirty turns cost the bot nothing until its report.
- **What a wake reads**: the bot's context, about 30,000 to 60,000 tokens (its tools list, 10,000
  to 14,000 for a root, `docs/research/tool-list-cost.md`; its notebook; its conversation since the
  last compaction), mostly from the prompt cache when warm; plus what it reads on purpose (a
  `session_read` page, up to 30,000 characters, about 7,500 tokens).
- **A day of ten pieces of work**: about 30 to 60 wakes, about 1 to 4 million tokens read, mostly
  cached. The work itself is the sessions' cost, as without a bot.
- **For comparison**, a bot woken at every turn end of ten busy sessions would take about 480 wakes
  a day; that is what waking only on the end of the work avoids.
- **Helpers on a small model**, and compaction at rest while the cache is warm, keep the rest small.
- **The Usage tab** shows each bot as a part of its own.

## Machines are one

A bot runs on one machine, chosen at creation (this one by default). It launches on another machine
with `machine`, reads, writes to and closes a session there as here, and a session it launched there
wakes it through the link. Every client of the user shows every bot, its conversation and its page,
as a session of another machine is shown; when the bot's machine is off, the bot is off, and what
wakes it waits there. No rule of its own.

## Proposals

| | Proposal | Section |
|---|---|---|
| P1 | A bot is a row of a `bots` table, its conversation stored as a session's events, with no row in any project's tree | "What a bot is" |
| P2 | Its home is the main checkout of a project of its scope, picked at creation | "What a bot is" |
| P3 | Its tools: a root's, reaching every root of its scope, plus `sessions` (its scope's roots and states) and `helper` | "What a bot is" |
| P4 | Its picture stored small, never sent to an agent | "What a bot is" |
| P5 | Pinning a session: `agent.pin`, "Stays open: never closed for inactivity" | "What a bot is" |
| P6 | `led` with a bot as its pilot: no end with the pilot, a wake on report, end, failure and question only, a reminder then a wake when it goes idle without reporting, no detach | "What wakes it" |
| P7 | `session_read` shows other agents' messages, framed as theirs | "What wakes it" |
| P8 | Outside its scope, a bot's call is refused before anything is asked | "Scope" |
| P9 | Its `tickets`, `forge` and `workspace` take a `project` of its scope | "Scope" |
| P10 | `roles/bot.md`, the default role, and the "solo" and "team" examples at creation | "What it may do alone" |
| P11 | The default role calls a work done only on evidence (its checks green) | "What it may do alone" |
| P12 | A helper is an agent of the bot's, not a session: worker tools, read only, a cheap model, shown in the rail | "Helpers" |
| P13 | The notebook: one text of at most 8,000 characters, `notebook {read, write}` | "The notebook" |
| P14 | Each bot's memory entries are its own, ranged by project; its note cap per day; its digest rebuilt at each compaction | "Memory" |
| P15 | Compaction at rest, memory first, a checkpoint with fixed sections, the user's messages word for word, the whole history searchable | "Compaction, invisible" |
| P16 | A run of a routine the bot owns wakes it with its result | "Routines" |

## The first slice

Small tickets, in this order, each usable on its own, each with its tests on the fake agent:

1. **Pinned sessions** (P5): "Stays open: never closed for inactivity" on any session, its daemon
   method, the pin on the row, the phone and command line places.
2. **A bot to talk to** (P1, P2, P4): the `bots` table, "New bot" (name, look, home project,
   mode, the default role), its agent process with a root's tools in its home place, the sidebar's
   "Bots" section, its page with its conversation, the default bot at start. Usable alone: a
   generalist that reads and acts in its home project.
3. **Its scope** (P3, P8, P9): the scope at creation and on its page; `sessions`; `session_read`,
   `session_send` and `agent_stop` across the scope with no leave of its own; launches and closes
   judged; refused outside.
4. **Sessions it launches** (P6, P7): `led` with a bot as pilot, the wakes on report, end, failure
   and question, the idle reminder, no end with the bot; two bots on one session.
5. **Its work on its page**: its open sessions with their states and links, its questions apart at
   the top, the phone's notification of its questions.
6. **The role** (P10, P11): `roles/bot.md`, the solo and team examples at creation, the role edited
   on the page, applied from its next start.
7. **Helpers** (P12): `helper`, read only on a small model, its report as the bot's next prompt,
   shown in the rail.
8. **The notebook** (P13): the tool, the store, its place after the cache boundary, given back at a
   restart, readable on the page.
9. **Invisible compaction** (P15): at rest, memory first, the checkpoint, the user's messages word
   for word, `history {search}`.
10. **Its memory** (P14): its own entries, the cap per day, the digest at each compaction.
11. **Its routines** (P16): a routine owned by a bot, its result waking it; the routines on its
    page. Then **the phone**: the Bots section and the app opening on the default bot.

## Later, if needed

- **A notion of task** for the bot (still open with the maintainer): one object per piece of work,
  with a state and who answers for it, as the references do (Linear's agent sessions, OpenBot's
  single owner per task).
- **Typed notebook entries** (work in progress with a link Flottille follows, a decision waiting
  for the user), and **types the bot defines**, if the free notebook and the pages above are not
  enough.
- **A place in no project**, for a bot with no files of its own.
- **External sources** (tracker mentions, chat tools) reaching a bot, which dispatches.

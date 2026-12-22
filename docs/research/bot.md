# Bots: someone the user talks to, who manages and can do everything

Research for #1895, milestone `v0.7 - Bot`. **No code in it.** It is the design to agree on before
any code: what the maintainer decided, what Flottille already has that a bot is made of, what is
new, and a first slice cut into small tickets. What is not one of the maintainer's decisions is a
**proposal**, numbered **P1** to **P17** in "Proposals" so that an answer can name it, and marked
**(P<n>)** where the text says it. Nothing here is decided by this note.

The products cited are public ones, from the references research done for this note (public
documentation read on 2026-12-16, nothing installed or tested).

## In short

- **A bot is someone the user talks to, who manages, and who can do everything**, as a lead does
  for the user: it splits the work, launches sessions, checks, and reports back. It uses the
  existing sessions as its means.
- **It is not a session.** It is its own object: an identity, a role, a scope, a look, a notebook,
  its tasks and a conversation, running an agent process. It is the parent of no session. It has a
  session's tools, under its own mode (Ask, Auto, Full), and one-shot helpers of its own.
- **Tasks come to it naturally**: from what the user asks, or from a routine. For each, it launches
  one or several sessions, follows them itself, and works out by itself whether things progress,
  where they stand and when they are done. A task is its own tracking, which also lets the user see
  where things stand; the user never manages one. A task belongs to exactly one bot, and is
  ephemeral: blocked a few days at most, never months. One that does not move wakes its bot until it
  moves or the bot drops it with a reason; what is meant to wait long is no task.
- **It is woken by the user's messages and by the sessions it launched** (when one ends its work,
  asks a question or fails). Those sessions are real root sessions, the user's own, with the same
  page as any other, and they never close with the bot. Other sessions of its scope never
  wake it; it reads them and acts on them when it wants. The sessions it launched work for it.
  No timed wake, no triage.
- **It is always on**: there is no stop; it can only be removed. When its machine is off or its
  process fails, it comes back by itself, `offline` meanwhile. To make it stop working, the user
  tells it.
- **Its scope is a free list of projects, or all, and the scope is its leave.** The gate's requests
  stay the user's.
- **What it may do alone is written in its role**, as text, which starts empty. Flottille gives the
  means for any way of working; the role decides.
- **Its page is its conversation**: its task cards, its question cards, its reports. Above it, a
  light list of its open tasks, empty when there is none. Everything else is in its settings.
- **Its notebook is its own free-text working state**, kept by Flottille and given back to it after
  a compaction or a restart, which, with its tasks, is what makes compaction invisible.
- **First slice**: thirteen small tickets, each usable on its own, at the end.

## Decided (maintainer)

The maintainer's list of decisions, as validated on 2026-12-16:

1. **The bot's page follows variant A of the prototype**: a "Bots" section in the sidebar, above
   the projects; the default bot opens at start.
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
14. ~~**A session knows nothing of a bot above it.** Nothing is coupled, and a bot can be made at
    any time.~~ **Replaced on 2026-12-19 (#2049): a session a bot launched works for the bot.** It
    is told so by the bot's name, reports to it and asks it, is never given About you (the bot
    keeps it: it talks to the user), writes its turns as a short work log, and answers the user
    when they write to it. A session the user opened is unchanged.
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
21. **The scope is free** (a list of projects, or all). **Each bot has its own memory.**
22. **What it does alone is written in its role, as text.** The usual mode (Ask, Auto, Full)
    applies to the bot.
23. **A bot can have routines**: the existing Routines, nothing remade.
24. **Compaction is Flottille's own business**: it must be invisible, wherever the recipe comes
    from.
25. **The notebook is the bot's tool: free text, with no types.** The user does not look after it.
26. **Its page shows what it has in progress from what Flottille already knows**: the sessions it
    launched that are still open, with their state and their pull request, and its routines. The
    decisions waiting for the user are its question cards.
27. **No "generalist or specialist" choice at creation, and no role templates**: the role is an
    empty field.
28. **The bot's page is its conversation.** The mode, the models, the scope and the role are in its
    settings; nothing is displayed permanently.
29. **The notebook is not shown on the bot's page.**
30. **The sessions a bot launches are real sessions**, with the same page as the others: a real
    session, nothing marks it. Its row has no bot avatar, which said nothing useful and read as if
    the bot were the one working; who launched it stays in the session itself (maintainer,
    12-19, #2042).
31. **Questions use the real ask card**, with its options and a free answer.
32. **The prototype follows the application's real design**, starting with the sidebar.
33. **Tasks are not real tasks**: they are the bot's tracking for itself, and for the user a way to
    see where things stand. The bot alone creates and keeps them, by splitting the user's request.
    They belong to a bot and are shown on its page; the user has nothing to manage. No global
    view, and no tasks for the user's own sessions. In the maintainer's words: "tasks come to it
    naturally; for each one it launches one or several sessions, and it works out by itself whether
    things progress, where they stand, and when they are done." A task is born from what the user
    asks, or from a routine; the task's card in the conversation shows its sessions and updates in
    place.
34. **No "stop" for a bot.** A bot is always on, and can only be removed. When its machine is off or
    its process fails, it comes back by itself, and its state says `offline`. To make it stop
    working, the user tells it.
35. **Sessions are attached to their task**, and the bot moves its state freely: to do, in
    progress, waiting for you, done, dropped.
36. **No task stays stuck, and none gets lost.** After N days without movement (3 by default, set
    per bot), Flottille wakes the bot, which must act: carry on with a concrete next step, or drop
    the task with a one-line reason. If the task still does not move, Flottille wakes the bot at
    each period, and the task shows `stuck for N days` in the bot's list: the user sees it at a
    glance, without its being put to them as a decision. Only the bot drops a task, always with its
    reason. Dropped tasks stay in the history and can be reopened.
37. **A task is ephemeral**: it may be blocked a few days, never months. The bot handles it, and its
    default role tells it so. What is meant to wait a long time, for whatever reason, is no task:
    the bot drops it and keeps it elsewhere (its notebook, the memory, or a routine that comes back
    to it).
38. **A bot can create a bot, the user's own**, as the user does with New bot. The bot it creates
    is in the user's list and is the user's to talk to, change or remove; it has no parent and
    knows nothing of its creator, whose name its page says once ("Created by"). It never gets more
    leave than its creator: a scope within its creator's, a mode at most its creator's. The
    creator is not woken by it and has no tool on it. Creating is the only bot action a bot has.
39. **A bot manages; its sessions do the work** (2026-12-19, #2050). What a bot is for is its
    role's business (a lead, a reviewer, a watcher of the forge…). Whatever its role, a bot knows
    what its role needs, delegates the work to sessions and checks it, does little itself, and
    tells the user only what needs them. A lead, for example, holds the tracker, what runs, what
    waits, the user's decisions and the project's memory, orders the work, delegates it and checks
    it. Its powerful tools are over the app (sessions, tickets, merges, routines, bots); its tools
    of work (`run`, file writes, `workspace`) are for unblocking what went wrong, at the margin,
    never for the work itself nor as routine housekeeping, and before an action that would lose
    anything it tells the user and lets them decide. **The sessions are the teams**: each gets one
    piece of work and has every tool to do it (its own workspace, its sub-agents for the code, the
    tests and the review, its pull request), reports to the bot, asks it its questions, and cleans
    up once merged; the user can look into any session or write to it. **The user talks to the
    bot.** It refines 11 and 15: the bot keeps a session's tools, but it manages, it does not do
    the work.
40. **A bot speaks to the user only through `tell`** (2026-12-19, #2048). Each turn it ended
    with text used to become a message to the user, so every wake (a session's report, a review
    sent back, a ticket filed) wrote to them, most of it of no use. Its message is now its `tell`,
    rendered whole (Markdown, tables, code, Mermaid), with its notification; everything else of a
    turn is its work, hidden on its page unless "Show its work" is on (its ⋯, remembered per bot).
    It answers every message of the user's with `tell`, a message of theirs read first and, mid
    turn, answered first; a turn the user started that ends without one is reminded once, then its
    last text is shown as its answer. When to tell is in its instructions, the role tunes it.
41. **A bot has no home project** (2026-12-20, #2072). Its scope is free: `all`, or a list of one
    or more projects, none forced. It runs in a folder of its own under Flottille's data, never a
    project's checkout; any work in a project goes through the sessions it launches. A call that
    names no project takes the only one of its scope, or is refused with those it may name. It
    replaces P2.
42. **A bot's state is said once** (2026-12-21, #2112). A face already says it: a face bot's row
    and header show no spinner and no state word; what a face cannot say is said by the row's mark
    only (the dot while it needs the user, the dashed ring while its machine is off, the small
    unread dot while a message it told is unseen), and the header names the machine only when it
    is off. A look that is no face says its state by its row's mark alone. The row's second line
    says only how many sessions it launched are open. It replaces the prototype's
    `{state} · N sessions` and its header's state word (#2042).

**Rejected**: a single bot; one pilot per session, "Give to", detach; the bot following sessions
(it would miss some); a wake every N minutes; a button to stop a bot; a bot without tools; and, from earlier versions of
this note, every root session of the scope reporting to the bot, a cheap triage of those reports,
role presets ("solo", "team") and a generalist or specialist choice at creation, a rail of
permanent sections on the bot's page, typed notebook entries, and variants B, C and D of the
prototype.

**Nothing is left open.** The proposals below are details of how it is built.

## What exists and is reused

| A bot needs | What Flottille has today | Where |
|---|---|---|
| An agent process, bare, under the gate | The runner of every agent: ACP, bare mode, Flottille's tools only, the gate on every call | `docs/design.md` §4; `crates/flottille/src/acp.rs`, `gate.rs` |
| A session's tools | `fs_read`, `fs_list`, `search`, `fs_write`, `fs_edit`, `run`, `workspace`, `tickets`, `forge`, `web`, `ask`, `memory` | `docs/tools.md`; `docs/design.md` §4.3 |
| To launch a session that tells it when it is done | `agent_launch {kind: "led", …}`: a root session of the project, the user's to talk to, which asks its pilot its questions and wakes it at its turn ends | `docs/tools.md`, "Sessions an agent starts"; `crates/flottille/src/launches.rs` |
| To read and act on a session | `session_read`, `session_send`, `agent_stop`, by id or title, across projects with `project` | `docs/tools.md`, "Sessions that read each other", "Sessions that talk to each other", "Ending another session" |
| A short helper | A one-shot agent with worker tools that ends with `report`, as an extension's agents are | `docs/extensions.md`, "Agents an extension launches" |
| To ask the user | `ask` and its card (options, a free answer, several questions), the bell, the phone's notification, `agent.answer` | `docs/tools.md`, "Answering an ask"; `docs/remote.md`, "Notifications" |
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
models, its own folder and its machine; its tasks beside it. Its conversation is stored as a
session's events are, so the window draws it with the conversation the session page already has,
but it has **no row in any project's tree**: it is not in a project's sidebar list, it counts in no
children cap, it is nobody's parent and nobody's child, and the inactivity sweep never looks at it.

**It runs an agent process** through the same runner as every agent (decision 11): bare mode,
Flottille's tools only, every call through the gate, in the mode the user sets on the bot (Ask,
Auto or Full, decision 22). Its process is started when it has something to answer, and released
when it is at rest, as an idle session's is.

**Its place.** Its files and commands need a folder: the bot works in a folder of its own under
Flottille's data, in no project (decision 41, which replaced P2's home project).

**Its tools** (decision 11) are a root session's, with these differences (P3):

- `session_read`, `session_send` and `agent_stop` reach every root session of its scope, whoever
  opened it, with no leave of its own (decision 9): the scope is the leave;
- `sessions` lists the root sessions of its scope with their states, their places, their pull
  requests and tickets, what `agent.list` gives the window today;
- `agent_launch` starts a session the user owns and the bot hears from ("What wakes it"), tied to
  one of its tasks;
- `bot_task` keeps its tasks ("Tasks"), `notebook` its notebook, `helper` starts a helper.

**It works on root sessions only** (decision 6): `session_read`, `session_send` and `agent_stop`
refuse a child of another session today, and keep refusing it.

**Its look** (decision 5): a colour, an icon of the kit's set, or a picture of the user's (PNG),
stored small by Flottille and never sent to an agent (P4). It is the bot's avatar: on its row and
its messages, not on the rows of the sessions it launched (decision 30).

**Pinning** (decision 3) is an option of any session ("Stays open: never closed for inactivity",
`agent.pin`, P5). A bot is not a session and needs none.

**Always on** (decision 34). A bot has no stop and no start: it exists until the user removes it
(its settings' "Remove bot…", with the one confirmation). Its process comes and goes as an idle
session's does, which the user never sees. When its machine is off, or its process fails past what
a restart fixes, its state says `offline`, and it comes back by itself when its machine is up or
its process starts again, resuming its conversation as a session resumes after a death
(`docs/design.md` §5.5); what woke it meanwhile waits for it. **To make it stop working, the user
tells it** ("stop everything", "leave the export"): it is its conversation, not a button. Removing a
bot ends its helpers; its routines and the sessions it launched stay, the user's.

## Tasks

**The bot's own tracking, and the user's way to see where things stand** (decisions 33, 35 to
37).

**A task is ephemeral** (decision 37): it is work under way, which may be blocked a few days, never
months. The bot handles it to its end. What is meant to wait a long time, for whatever reason (an
idea for later, a release in three months, a ticket parked by the team), is **no task**: the bot
drops it with its reason and keeps it elsewhere, in its notebook, in the memory (`memory note`), or
in a routine that comes back to it. Its default role says so ("What it may do alone").

- **A task is born from what the user asks**: the bot splits a request into one or several tasks
  ("fix the login, then add the export" is two), or from a routine's run that leaves work to do.
  The bot alone creates and updates them; the user never makes, edits or closes one.
- **For each task it launches one or several sessions**, and follows them itself: they wake it at
  the end of their work, on a question, on a failure ("What wakes it"), and it reads them when it
  wants.
- **Its sessions are attached to it** (decision 35): the bot attaches a session when it launches it for the
  task, and may attach more later (a session it launched for another reason, one of its scope it
  works with).
- **Its state is the bot's judgement** (decision 35), not a copy of its sessions' states. The bot moves it freely
  between **to do**, **in progress**, **waiting for you** (the bot asked the user something this
  task needs), **done** and **dropped**. A session that reported is not a task done: the bot checks the work, opens or merges the pull
  request as its role says, and only then says done. **"Done" carries the link of what proves it**
  (a merged pull request, a green run, a closed ticket): the tool refuses "done" without one (P6),
  as Hermes accepts "done" only when a pull request's required checks pass.
- **Its links**: its sessions, its pull request, its ticket. Flottille draws each linked session's
  and pull request's current state from what it already knows; the bot keeps only the links.
- **It belongs to exactly one bot**: the one that created it. It is never shared between bots and
  never handed to another bot; a second bot that works on the same session keeps tasks of its own.
  It is shown on its bot's page and nowhere else: no global view, no task for the user's own
  sessions.
- **Dropped only by the bot, always with a reason**: one line, said in the conversation (`Dropped
  "Add the export": the ticket was closed as a duplicate`). Flottille never drops a task.
- **The tool** (P7): `bot_task {action: add | update | attach | reopen, title?, state?, sessions?,
  pull?, ticket?, proof?, reason?}` (`reason` required to drop) (its name apart from the project's `tasks`, which are commands to run). Answered at
  once, kept in the store with the bot.

**In the conversation, the card the bot posts when it starts work is the task's card**: its title,
its state, and its sessions with their states (`Sessions · 2 launched · 2 running`), each a link to
its page. It **updates in place**: a session that ends, a state the bot changes, a pull request
linked, "done" with its proof. The bot does not post a new message for what the card already says;
it tells the user (`tell`, decision 40) only what finishes or needs them.

**The light list at the top of the conversation** shows the open tasks, one line each (title,
state), each with its sessions folded under it. It **shows nothing when there is none**: no empty
state, no frame. A task done or dropped leaves the list (its card stays in the conversation); one
waiting for the user says so in its line, its question being an ask card below; one stuck says for
how long (P8).

**A task never stays stuck, and never gets lost** (decision 36):

- **Flottille watches every open task.** A task that has not moved for N days (no state change and
  no activity in its sessions; 3 by default, set per bot) wakes its bot with `"Add the
  export" has not moved for 3 days: carry it on with a concrete next step, or drop it with its
  reason`. The bot must act: carry it on (a message to a session, a new session, its own `ask` if it
  needs the user, its own choice), or drop it with a one-line reason.
- **If it still does not move**, Flottille wakes the bot again at each period, and the task's line
  in the list says `stuck for 6 days`, in sight at a glance. It is never pushed at the user as a
  decision: tasks are the bot's.
- **Only the bot drops a task**, always with its reason, said in the conversation. Flottille never
  drops one by itself.
- **A task waiting for the user** is waiting on the bot's `ask`: it follows the reminders of what is
  unanswered that exist today (`docs/design.md` §5.2), not this watch.
- This is no wake at a fixed interval (decision 12): the sweep that already runs reads each open
  task's last movement, and a bot is woken only for a task that has not moved.

**Done and dropped tasks leave the list** (decision 36) and stay in the task history (the ⋯ menu, "Tasks"), each
with its proof or its reason; the bot may reopen one (`reopen`), which puts it back in the list.

This list is what "what it has in progress" (decision 26) becomes: the sessions it launched and
their pull requests, grouped by the task they serve. Decisions waiting for the user stay the bot's
ask cards (decision 31), gathered with every other one by the bell.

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
| **One of its tasks has not moved for N days** | Flottille's watch of open tasks ("Tasks"). |

**Never**: the turn ends of a session it launched (only its end of work, its questions, its
failures); any session it did not launch, whatever its scope; a timer at a fixed interval; a gate request (it is the
user's). A session the bot launched works for it (decision 14, replaced on 2026-12-19): its
instructions name the bot it reports to and asks. There is no sorting of what wakes it (decision
13): everything that wakes it reaches it. What the user sees of it is what it tells (decision 40);
what woke it, and the rest of its turns, is its work, shown with "Show its work".

**Using `led`, and what changes in it** (P9). A session the bot launches is `agent_launch` with
`kind: led`, and the relation that exists today carries most of it: the session is a root of its
project, the user's to talk to, in the sidebar; its questions go to its pilot; its pilot is told of
its end. What changes:

- **Its pilot is a bot**: `led_by` names the bot, not an agent of the tree.
- **It does not end with its pilot**: "The pilot ends" (`docs/tools.md`) does not apply; a bot never
  stops, and a bot removed leaves its sessions as they are.
- **It wakes the bot at the end of its work, not at each turn end**: on `report`, on its end, on a
  failure, and on an `ask`. A turn that ends with neither a report nor a question wakes nobody; if
  the session then sits idle for 10 minutes, Flottille reminds it once to end with `report` or
  `ask`, as a child is reminded today, and a second idle turn wakes the bot (`went idle without
  reporting`). The user's own messages to it meanwhile are said in that wake.
- **No detach and no "Give to"**: the relation is only who hears of its end.
- **What stays**: the user writes to it directly, as to any session; "no chain without the user" (a
  session the bot launched starts one of its own only as base); the fifty-message pause between it
  and the bot without the user.

**A real session** (decision 30): its page is any session's page. Its only mark is the bot's
avatar on its sidebar row; nothing changes in its header.

**Two bots on one session** (decision 8): no lock. Each writes when it wants, the messages queue as
any message does, each delivered between the session's turns under a line naming its sender, and
`session_read` shows each bot the other's messages (today it leaves other agents' messages out: it
gives them, framed as theirs, P10). Only the bot that launched a session is woken by it.

## Scope

A free list of projects, or all (decisions 4, 21), set in the bot's settings.

- **The scope is the leave** (decision 9). Inside it, the bot asks no leave per pair of sessions,
  and a launch or a close in another project of its scope, or a close of a session it did not
  launch, is judged in its mode rather than held for the user every time. Every call is still
  judged in its mode; what the gate holds for the user stays the user's.
- **Outside it, refused before anything is asked** (P11): `refused: kit is not in this bot's scope
  (app, site): the user changes it in the bot's settings`.
- **"All"** follows the projects as they are registered.
- **The home project** is always in the scope; its other tools (`tickets`, `forge`, `workspace`)
  take a `project` of its scope (P12), so that it closes a ticket or removes a workspace anywhere it
  works without asking a session to. (Replaced by decision 41: no home project; a call names its
  project unless the scope has only one.)

**By project or by role, still open.** Nothing at creation asks the user to choose. The references
lean one way: the products cited split their agents by role or by job, rarely by project (a single
Devin or `@Cursor`; Factory's worker, validator and research agents; Grok Bot's chief of staff
above specialists; OpenBot's agents by role), and use the project as a boundary of memory and
rights, not of who one talks to. With a free scope, either way is a matter of what the user puts in
it.

## What it may do alone: the role

**Autonomy lives in the role, as text** (decisions 19, 22, 27). The role is an empty field when a
bot is made, with a neutral placeholder (`What this bot may do alone, and what it asks you first`),
and no template. Flottille gives the means for any way of working: a bot told to pick its work and
merge once the checks are green, the user testing once deployed, and a bot told to work only on the
tickets the user gives, to show the visual result and wait for the user's word, to wait for the
team's review and to ask before merging, use the same means:

- **asking the user**: `ask`, the real ask card with its options and a free answer, gathered by the
  bell and notified on the phone;
- **showing a result**: a picture in its message, a preview link (`show_link`), a screenshot from a
  browser connection;
- **waiting on a review**: `forge subscribe` with `review` and `approved`, which wakes it;
- **merging**: `forge`, judged as a write in its mode.

**Common to every bot, fixed by Flottille**: the gate's requests stay the user's (decision 9). A bot
has no `approval_answer` for them and none is added; it presents them, the user answers them from
the card or the notification without opening the session (decision 10).

**What Flottille tells every bot** (its default role's fixed part, before the user's role, P13):
what a task is (work under way, to its end, blocked a few days at most; what is meant to wait long
is no task, but a note, a memory or a routine, decision 37); split the user's request into tasks and
keep them; act when a task has not moved (carry it on or drop it with its reason); tell the user
(`tell`, decision 40) only what finishes or needs them; call a task done only with its proof; it
manages and does little itself (decision 39): one piece of work, one session, launched with its
own workspace, in order of priority and within the limits its role sets, which organises itself,
reports, asks and removes its workspace once merged; it answers a session's question itself when
it can, the user only when the decision is theirs; it checks the result and never redoes it, asks
the session to fix or clean rather than doing it, and keeps its tools that change files or
checkouts for unblocking what went wrong, at the margin; use a helper for a short read. How it
works is Flottille's; what it may do alone is the user's role.

## Helpers

One-shot helpers of its own (decision 6): a lookup, a summary, reading many files. A helper is an
agent of the bot's, **not a session** (P14): worker tools, read only by default, a cheap model, in
the bot's home place, ended by its `report`, which is the bot's next prompt. It has no row in the
sidebar; a quiet line in the conversation says it runs and folds away when it reports. It counts in
the home project's children cap, as an extension's agents do. (Replaced by decision 41: it runs in
the main checkout of the project it names, counted in that project's cap.)

**The model and effort** of what it launches: a default per kind in the bot's settings (sessions:
the strong model the user picks; helpers: a small one), passed as `model` and `effort`, which
`agent_launch` takes today; the user's word in the conversation wins.

## The notebook

**The bot's own free-text working state, for itself** (decision 25): what it is in the middle of,
why, what it waits for, its next steps. Its tasks carry what can be tracked; the notebook carries
the rest.

- **One text, no types**, written by the bot with a tool (`notebook {read | write}`, P15), at most
  8,000 characters, the cap said in the tool's answer so that the bot prunes it rather than piles
  on.
- **Kept in Flottille's database**, with the bot, not in a file.
- **Not shown on the bot's page** (decision 29): at most a read-only entry in the page's ⋯ menu,
  "Notebook", which the user may open and never has to.
- **After the cache boundary**, in the bot's own part of its context, never in the shared part.
- **Given back only at a compaction or a restart**, never rewritten in its context in between: the
  bot's writes go to the store, and its context keeps the copy it was given, so the cache holds.

## Memory

**Each bot has its own memory** (decision 21), and it must be excellent (decision 18). 0.6's memory
(`docs/memory.md`) is the base: entries of a project and global ones, notes filed by the memory
writer, the digest, `recall`. There are **three kinds of memory, each with one role** (the
maintainer's decision for #1967, which replaces the wording of P16):

1. **The project's memory**, shared by everything that works on the project, sessions and bots
   alike. A bot's note about a project goes into that project's memory, tagged with who wrote it
   ("noted by Dev"): what a bot learns about a project serves its sessions, and what the sessions
   learn serves the bot.
2. **The global memory** (the user's preferences, how they work), read by every session and every
   bot, as today.
3. **One memory per bot**: what concerns that bot's role and way of working (how the user wants it
   to report, what it may do alone, its habits). Only that bot reads and writes it; no other bot and
   no session reads it.

The memory writer sorts a bot's note into one of the three, by what it is about. The bot recalls
from the projects of its scope, the global memory and its own; **its note cap counts per day**, not
per session (an agent may file at most 20 notes per session, and a bot lives for months); **its
digest is built again at each compaction**, not once at its start. A bot's own memory is shown in
its settings (⋯ → Memory), with the same list and actions as the Memory tab.

The notebook and the tasks are not memory: memory keeps lasting facts (decisions, preferences, what
was learned), the notebook and the tasks this bot's work in progress.

## Compaction, invisible

Flottille's own (decisions 18, 24). The user almost never sees it, because nothing they said and
nothing that waits can be lost in it (P17):

1. **When the bot is at rest**: between two wakes, never during a turn, while its cache is warm,
   so that the user never waits for it.
2. **Memory first**: a turn of the bot's own, not shown, files what should last (`memory note`)
   and brings its notebook and tasks up to date.
3. **A checkpoint with fixed sections**, written from the notebook, the tasks and Flottille's state:
   its goal, what waits for the user, the open tasks with their sessions and states, what is next,
   what is done, decisions taken, constraints, exact names and identifiers, what is not verified.
   No section is left out, and each checkpoint updates the previous one rather than summarising a
   summary.
4. **The user's messages kept word for word**, every one since the bot started, and its last
   turns as they are.
5. **The exact earlier text stays searchable**: the whole conversation is kept in the store, and a
   tool of the bot's searches it (`history {search}`), so that nothing is lost by being left out.
6. The new context: the role, the rules, the tools (cached), then the notebook, the checkpoint and
   the user's messages. The conversation shows nothing.

## Routines

A bot can own routines (decision 23): the existing Routines, with their schedules, events, modes and
results. A routine it owns runs as every routine does, a new root session of its project; its
result wakes the bot, which makes a task of it when there is work to do, and says in its
conversation only what needs the user. The bot makes and edits them with `routine`, as any root
does, through the gate; they are listed in its settings.

## The bot's page

Variant A, in the application's real design (decisions 1, 28, 32):

- **A "Bots" section heads the sidebar**, above the projects: one row per bot, its avatar and name,
  a count of its questions waiting, its state (in a turn, at rest, `offline`). "New bot" opens
  the creation dialog: a name, a look, and the role, an empty field with its placeholder; the rest
  has defaults (its scope all projects, its mode the one of new sessions, its home project the first
  of its scope; the home replaced by decision 41: none), changed in its settings. The section folds as the others do.
- **The default bot opens at start**; the user marks it from its row's menu. With no bot, the
  window opens as today.
- **The page is its conversation**: the header says its name, its avatar and its state, nothing
  more; the light list of its open tasks sits above the messages, empty and invisible when there is
  none; the conversation holds its messages, its task cards and its ask cards; the composer at the
  bottom.
- **Its settings** (the header's ⋯ menu): its role, its scope, its mode, its models (sessions,
  helpers), its home project (replaced by decision 41: none), its look, its routines, the days
  before a task counts as not moving;
  a read-only "Notebook" and the task history; and "Remove bot…". There is no Stop and no Start
  (decision 34).
- **Motion**: a task's line unfolds and fades in, its state and its sessions' states cross-fade, a
  task done folds away; a task card updates in place, each changed line cross-fading; the list
  appears and leaves with its first and last task; switching bots cross-fades; as
  `docs/reference/gpui.md` says, with the kit's components.

**The phone**: the Sessions destination starts with the Bots section and the app opens on the
default bot's page, the same tasks and cards; the notifications are its questions (and the gate's
requests, as today).

## The gate's part

- **Every call of the bot is judged in its mode** (Ask, Auto, Full), as any root's.
- **The scope is the leave** (decision 9): inside it, no leave per pair, and launches and closes in
  other projects are judged rather than held every time. Outside it, a refusal first.
- **The gate's requests stay the user's**: the bot answers none, and they reach the user as a card
  and a notification, answered without opening the session (decision 10).
- A session the bot launched starts one of its own only as base, as today.
- A bot's role text cannot change any of this.

## Cost

Counted **per task**, not per turn, since only the end of a session's work wakes the bot. **Every
figure is a guess**: nothing has been measured yet.

- **Wakes per task**: the user's request (1, shared by the tasks it splits into), a question of a
  session (0 to 2), its report (1 per session), the pull request's checks or review (1 or 2), its
  merge (0 or 1): **about 3 to 6**. A session's thirty turns cost the bot nothing until its report.
- **What a wake reads**: the bot's context, about 30,000 to 60,000 tokens (its tools list, 10,000
  to 14,000 for a root, `docs/research/tool-list-cost.md`; its notebook; its conversation since the
  last compaction), mostly from the prompt cache when warm; plus what it reads on purpose (a
  `session_read` page, up to 30,000 characters, about 7,500 tokens).
- **A day of ten tasks**: about 30 to 60 wakes, about 1 to 4 million tokens read, mostly cached.
  The work itself is the sessions' cost, as without a bot.
- **For comparison**, a bot woken at every turn end of ten busy sessions would take about 480 wakes
  a day; that is what waking only on the end of the work avoids.
- **Helpers on a small model**, and compaction at rest while the cache is warm, keep the rest small.
- **The Usage tab** shows each bot as a part of its own.

## Machines are one

A bot runs on one machine, chosen in its settings (this one by default). It launches on another
machine with `machine`, reads, writes to and closes a session there as here, and a session it
launched there wakes it through the link. Every client of the user shows every bot, its
conversation and its tasks, as a session of another machine is shown; when the bot's machine is
off, the bot shows `offline`, what wakes it waits there, and it comes back by itself with its
machine. No rule of its own.

## Proposals

| | Proposal | Section |
|---|---|---|
| P1 | A bot is a row of a `bots` table, its conversation stored as a session's events, with no row in any project's tree | "What a bot is" |
| P2 | Its home is the main checkout of a project of its scope (replaced by decision 41: no home project) | "What a bot is" |
| P3 | Its tools: a root's, reaching every root of its scope, plus `sessions`, `bot_task`, `notebook`, `helper` | "What a bot is" |
| P4 | Its picture stored small, never sent to an agent | "What a bot is" |
| P5 | Pinning a session: `agent.pin`, "Stays open: never closed for inactivity" | "What a bot is" |
| P6 | "Done" is refused without its proof's link | "Tasks" |
| P7 | `bot_task {add, update}`: a title, a state, its sessions, pull request, ticket, proof | "Tasks" |
| P8 | A task done or dropped keeps its card in the conversation, its last state shown | "Tasks" |
| P9 | `led` with a bot as its pilot: no end with the pilot, a wake on report, end, failure and question only, a reminder then a wake when it goes idle without reporting, no detach | "What wakes it" |
| P10 | `session_read` shows other agents' messages, framed as theirs | "What wakes it" |
| P11 | Outside its scope, a bot's call is refused before anything is asked | "Scope" |
| P12 | Its `tickets`, `forge` and `workspace` take a `project` of its scope | "Scope" |
| P13 | Flottille's fixed instructions to every bot (tasks, reports, proof, when to launch), before the user's role | "What it may do alone" |
| P14 | A helper is an agent of the bot's, not a session: worker tools, read only, a cheap model | "Helpers" |
| P15 | The notebook: one text of at most 8,000 characters, `notebook {read, write}`, read-only in the ⋯ menu | "The notebook" |
| P16 | Each bot's memory entries are its own, ranged by project; its note cap per day; its digest rebuilt at each compaction | "Memory" |
| P17 | Compaction at rest, memory first, a checkpoint with fixed sections, the user's messages word for word, the whole history searchable | "Compaction, invisible" |

## The first slice

Small tickets, in this order, each usable on its own, each with its tests on the fake agent:

1. **Pinned sessions** (P5): "Stays open: never closed for inactivity" on any session, its daemon
   method, the pin on the row, the phone and command line places.
2. **A bot to talk to** (P1, P2, P4): the `bots` table, "New bot" (a name, a look, an empty role),
   its agent process with a root's tools in its home project, the sidebar's "Bots" section, its
   page as its conversation with its header, its settings, the default bot at start; always on,
   `offline` and back by itself, "Remove bot…", no Stop. Usable alone: a bot that reads and acts in
   its home project. (The home replaced by decision 41: it runs in a folder of its own.)
3. **Its scope** (P3, P11, P12): the scope in its settings; `sessions`; `session_read`,
   `session_send` and `agent_stop` across the scope with no leave of its own; launches and closes
   judged; refused outside.
4. **Sessions it launches** (P9, P10): `led` with a bot as pilot, the wakes on report, end, failure
   and question, the idle reminder, no end with the bot, the avatar on the row; two bots on one
   session.
5. **Its questions**: the bot's `ask` as the real ask card in its conversation, gathered by the
   bell, notified on the phone.
6. **Tasks** (decisions 35, 37; P6, P7, P8): `bot_task`, sessions attached, the five states, the task card posted when
   it starts work and updated in place with its sessions' states, the light list at the top with its
   sessions folded, "done" with its proof, "dropped" with its reason, the history and `reopen`;
   the default role saying what a task is and that what waits long is no task (P13).
7. **Tasks that do not move** (decision 36): the watch in the sweep, the wake after N days, the wake at each
   period after it, `stuck for N days` in the list, the setting per bot.
8. **Helpers** (P14): `helper`, read only on a small model, its report as the bot's next prompt, a
   quiet line while it runs.
9. **The notebook** (P15): the tool, the store, its place after the cache boundary, given back at a
   restart, read-only in the ⋯ menu.
10. **Invisible compaction** (P17): at rest, memory first, the checkpoint from the notebook and the
   tasks, the user's messages word for word, `history {search}`.
11. **Its memory** (P16, three kinds since #1967): a project's, the global one and its own, the cap
    per day, the digest at each compaction.
12. **Its routines**: a routine owned by a bot, its result waking it and becoming a task when there
    is work; its routines in its settings.
13. **The phone**: the Bots section, the app opening on the default bot, its tasks and cards.

## Later, if needed

- **Typed notebook entries** and **types the bot defines**, if the free notebook and the tasks are
  not enough.
- **A place in no project**, for a bot with no files of its own.
- **External sources** (tracker mentions, chat tools) reaching a bot, which makes tasks of them.

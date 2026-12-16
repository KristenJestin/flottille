# Bots: interlocutors over the sessions

Research for #1895, milestone `v0.7 - Bot`. **No code in it.** It is the design to agree on
before any code: what the maintainer decided (2026-12-14 and after), what Flottille already has
that a bot is made of, what is new, and a first slice to build and try. Everything that is not
one of the maintainer's decisions is a **proposal**, numbered **P1** to **P24** in "Proposals for
the maintainer" so that an answer can name it, and marked **(P<n>, proposed)** where the text
says it. Nothing here is decided by this note.

## In short

- **A bot is the user's conversation over the sessions.** The user asks it; it starts sessions,
  talks to them itself, answers what it can, closes what is done, and brings the user only what
  must be theirs. The user can still open a session, and talk to any session, directly: a bot is
  the default way in, not the only one.
- **A bot can do everything in its scope**, on every root session there, whether the user or the
  bot opened it: read it, write to it, answer its questions when the gate allows, launch new
  sessions, close them. **Several bots may act on the same session.** The user manages no
  hand-over: nothing is given, taken back or owned.
- **Several bots, each with its own role, scope and look**: a dev bot over the code projects, a
  docs bot over the site, a personal one. A "Bots" section heads the sidebar, above the projects,
  and the default bot opens at start: one place to look.
- **A bot is woken only by the sessions it follows.** Following is the bot's own act: it follows
  what it launched and what it wrote to, and may follow or unfollow any session of its scope.
  Several bots may follow one session; no session broadcasts to every bot. A session's row shows
  which bots follow it, as small marks.
- **A bot is a session, not a second system.** It is a root session, pinned, with a role text of
  its own and gathered updates. It uses what a lead already has (`agent_launch`, `session_send`,
  `session_read`, `agent_stop`, the `session-turn-ended` wakes, subscriptions, routines, the gate);
  what changes is said in "What is new".
- **It never does the work itself**: a work session for any change, a helper for a short read; a
  bot has no file write and no `run`.
- **Plain turn ends never wake it**: they are gathered and ride on its next real wake; an optional
  cheap triage may decide to wake it sooner; no timed wake by default.
- **Its memory is Flottille's own** (`docs/memory.md`), taken as 0.6 built it; a bot reads the
  real state (sessions, tickets, Progress) rather than remembering it. Where 0.6's memory does not
  fit a session that lives for months, this note says where, and proposes; 0.7 may change it.
- **The gate's requests stay the user's.** A bot presents them; it never answers them, and it has
  no tool for it. That is the one rule common to every bot. Every call of a bot is judged in its
  tree's mode as any lead's.
- **First slice**: one bot, pinned, with its page, the default role, its scope, following, work
  sessions and helpers, and gathered updates, in a project's main workspace, reusing the rest.
  Nothing in it limits the user to one bot. Nine steps, at the end.

## Decided (maintainer)

From #1895 (2026-12-14), the maintainer's answers to this note's first version (2026-12-16), their
reading of the clickable prototype the same day, and their answer to its pilot model:

1. **A bot is the user's interlocutor.** It talks to the sessions itself and launches new ones.
2. **Several bots, not one** (2026-12-16; it replaced the first version's "one per user"). The user
   may have several bots, each a root session with its own role text. Only one would be a bad
   idea.
3. **Pinned is something a session can be** (2026-12-16). The user can pin a session so that it is
   never closed for inactivity; a bot is pinned, and the user may pin any session the same way.
4. **The disturbance rule is per bot** (2026-12-16). Each bot's role text holds its own rule; what
   is common to all and fixed by Flottille is only that the gate's requests stay the user's.
   `roles/bot.md` is a default role text a new bot starts from, editable per bot.
5. **The prototype's variant A** (2026-12-16): a "Bots" section in the sidebar, above the
   projects; the default bot opens at start; a bot's page is its conversation and a rail of three
   sections, Waiting for you, Following and Role.
6. **A bot covers several projects** (2026-12-16): its scope is a list of projects, or all. It
   still lives in one project's main workspace (or in none, later).
7. **Its look is the user's** (2026-12-16): a colour, an icon of the kit's set, or a picture (PNG)
   of their own.
8. **It works on root sessions only** (2026-12-16), the sidebar's sessions, never on their
   sub-agents directly: a root's children stay that root's business, seen through it.
9. **It has one-shot helpers of its own** (2026-12-16): it starts sessions and children for short
   tasks.
10. **A bot can do everything in its scope, with no hand-over** (2026-12-16; it replaced this
    note's "one pilot per session"). "I don't want to have to manage it. If we introduce bots, we
    introduce a guy who can do everything." On every root session of its scope, whoever opened it,
    a bot reads its conversation, writes to it, answers its questions when the gate allows,
    launches new sessions and closes them. **Several bots may act on the same session**: "locking
    ourselves into a notion of piloting is a bad idea for bots." There is no "Give to", no detach
    and no owner.
11. **Its memory is Flottille's own.** The product lives without any outside memory tool. 0.6's
    memory (#677, #938) is the app's base memory, not built for the bot nor aimed at it
    (`docs/memory.md`, decision 4); 0.7 may take it as it is, improve it or change it. A bot keeps
    what lasts (what it follows, the user's preferences, decisions taken) outside its
    conversation, compacts regularly, and reads the real state from Flottille rather than
    remembering it.
12. **A rendering of its own**: the user's conversation with it, its actions as cards (a session
    started, a result, "your call needed"); the projects' sessions stay in the sidebar as the place
    to dig in.
13. **A rule for disturbing the user**: a bot answers alone what it can and raises only what must
    be the user's. The gate's requests stay the user's: a bot presents them, never approves in
    their place.
14. **Cost**: wakes are batched rather than a turn per session's turn, possibly a cheaper model to
    sort and the strong one to decide.
15. **Inputs**: the phone from the start (it is the same conversation, on the phone); external
    sources (tracker mentions, chat tools) later, all arriving at a bot, which dispatches.
16. **Both ways in**: the user keeps opening sessions directly; a bot is the default way in. A
    transition, not a switch.

## What exists and is reused

Every line here is built and documented, as it is today. "What is new" says what a bot changes.

| A bot needs | What Flottille has today | Where |
|---|---|---|
| To start a session for a piece of work | `agent_launch {kind: "led" \| "handed", title, brief, workspace? \| new_workspace?, project?, machine?, model?, effort?}`: a real root session of the project, in its own workspace or `main`, judged as a write | `docs/tools.md`, "Sessions an agent starts"; `crates/flottille/src/launches.rs` |
| A short helper in its own place | `agent_launch {kind: "child", …}`: a part of its task, in its place, that reports to it | `docs/tools.md`, "The tree's tools" |
| To hear a session | The following: a subscription of the source `session`, a `session-turn-ended` delivery at each end of its turn, with why (asked, reported, failed, ended), its last message cut at 2,000 characters, its open questions and the requests waiting for the user; ended by `forge unsubscribe {session}` | `docs/tools.md`, "Following a session"; `crates/flottille/src/subscriptions.rs` (`TURN_ENDED`) |
| To talk to a session | `session_send`, judged as a write; to a session it did not start, the user's leave once per pair | `docs/tools.md`, "Sessions that talk to each other" |
| To read a session | `session_read`, a page at a time, framed as data, its open questions first; a child is refused (read through its parent) | `docs/tools.md`, "Sessions that read each other"; `crates/flottille/src/session_read.rs` |
| To close a session | `agent_stop` on a session it leads (judged); any other is held for the user every time | `docs/tools.md`, "Ending another session" |
| To answer a session's question | A led session's `ask` goes to its pilot, who answers with `session_send`; a message the user writes answers every ask open | `docs/tools.md`, "Where a question goes", "Answering an ask" |
| The user talking to a session another agent started | The user's message goes straight to the session; the agent is not asked, and its next wake says the turn followed the user's own message | `docs/tools.md`, "Sessions an agent starts" |
| To ask the user | A root's `ask` goes to the user: the ask card, the inbox, `agent.answer` | `docs/tools.md`, "Answering an ask" |
| To wait on the outside | `forge subscribe`, `tickets subscribe`, `wake`, automatic subscriptions | `docs/design.md` §5.6 |
| Work that starts by itself | Routines, with `routine` for an agent and their result rung to the user | `docs/design.md` §5.10, `docs/tools.md` "Routines" |
| Not to be woken in loops | A following pauses after fifty messages between the two agents without the user | `docs/tools.md`, "No endless back and forth" |
| A long life | Compaction by the compactor or the agent's own handoff (`summary` of `compaction.toml`), same agent id, `<flottille_state>` with its children, subscriptions and runs; compaction before the cache expires | `docs/design.md` §5.8; `crates/flottille/src/compaction.rs` |
| Surviving restarts and deaths | A restart resumes every session as it was; a death loads the same session; nothing delivered twice; an ended root is resumed with `agent.resume` | `docs/design.md` §5.5; `docs/agents.md` |
| A spent quota | The session waits for its reset and may resume at it | `docs/design.md` §5.9 |
| A read-only tree | A Read only routine's session and every child it makes: the gate refuses every write, in every mode | `docs/design.md` §5.10, "The mode" |
| Memory | `memory {note, recall, show, types}`, the start digest, the global entries in the hub | `docs/memory.md`; `crates/flottille/src/memory*.rs`, `memory_tool.rs` |
| Other projects | `agent_launch` and `session_send`/`session_read` with `project`, held for the user | `docs/tools.md`, "In another project" |
| Other machines | `agent_launch` with `machine`; every tree tool reaches a session of another machine as one of this machine | `docs/tools.md`, "The tree's tools"; `docs/remote.md`, "Machines are one" |
| The tickets and their state | `tickets` (with `progress`), `forge`, the project's Progress page | `docs/tickets.md`, "Progress" |
| What waits for the user | The notification centre (`notifications.list`), the inbox (`inbox.list`), the session page's "Waiting for you", the following's "Waits for you" line | `docs/design.md` §10, §5.6 |
| The phone | The Android app: Needs you, Sessions, Machines; the session page with the conversation live, the ask card and the requests; notices through the hub (kinds and ids only) | `docs/remote.md`, "The Android app", "Notifications"; `crates/flottille-mobile`, `crates/flottille/src/phone.rs` |
| A role's text | Roles are data: a template of `crates/flottille/roles/` and a few flags; an agent's instructions are built once from it, when it is created | `crates/flottille/src/roles.rs` (`ROLES`) |

The pilot door (`flottille mcp`, `crates/flottille/src/pilot.rs`) is how an agent **outside**
Flottille drives it today, and is how the maintainer works now. A bot is the same job done
**inside**: in bare mode, under the gate, with the deliveries instead of polling. The pilot door
stays as it is.

## What is new

### What a bot is

**The smallest model: a bot is a pinned root session whose role is `bot`**, with a scope and a
look kept beside it. No new kind of agent, no count: the user may start as many as they want, and
nothing in the code checks for one. **(P1, proposed)** What makes a bot different from any
session is only:

- **its role text**: the bot role, started from the default `roles/bot.md` and edited per bot
  ("The bot role");
- **pinned**: it stays open, never closed for inactivity ("Pinned"), which any session may also
  be;
- **its scope** and **its look**: where it may act, and how it is drawn ("Scope", "Its look");
- **following**: it chooses the sessions it hears ("Following");
- **gathered updates**: plain turn ends of what it follows are gathered, not a wake ("Gathered
  updates");
- **no file write and no `run`**: it reads and delegates ("Work sessions and helpers");
- **its page**: its row in the sidebar's Bots section, its rail ("The bot's page");
- **the memory points** of a session that lives for months ("Memory").

Everything else is any root's: it is started, resumed, stopped, judged and compacted as one.

**It works on root sessions only** (decision 8). Its tools already say so: `session_read`,
`session_send` and `agent_stop` refuse a child of another session, and the `agent_*` tools reach
only its own children. A root's children are seen through that root (its reports, its
`session_read`), never woken toward the bot, never written to by it.

**It never does the work itself** (decision 9): it reads and delegates, to a work session or a
helper ("Work sessions and helpers", below).

### What a bot may do in its scope

Decision 10, said as the tools would do it. Inside its scope, on every root session, whoever
opened it:

| A bot | With | What changes from a lead today |
|---|---|---|
| reads its conversation | `session_read` | no leave per pair asked of the user |
| writes to it | `session_send` | no leave per pair asked of the user; judged as a write, as ever |
| answers its questions | `session_send`, which closes the open `ask` it answers | a bot following the session may answer a question asked of the user (P23) |
| launches new sessions | `agent_launch` | in another project of its scope, judged rather than held every time |
| closes them | `agent_stop` | a session it did not launch, judged rather than held every time |

**The scope is the user's leave, given once** (P12, proposed). Today these leaves are asked per
pair of sessions, and a launch or a close in another project is held for the user every time,
because the agent asking is any session. A bot is not any session: the user made it, chose its
scope and its role, and asked it to act there. So inside its scope the bot asks no leave of its
own; **every call is still judged in its tree's mode** (a card in Ask, the judge in Auto, passed
in Full), and what the gate holds for the user stays held. Outside its scope nothing changes but
a refusal before anything is asked (P3).

**Sessions a bot launches are the user's** (P24, proposed). A bot launches with `kind: handed`, and
follows what it launched ("Following"): the session is a root of its project, the user's to talk
to, with no pilot. Its questions go to the user, and every bot following it sees them and may
answer (P23). Nothing ends with a bot but its own helpers: a session it launched lives on when the
bot stops, and is closed by the user, by that bot or by another bot of its scope. "No chain without
the user" holds as for any session an agent launched: such a session starts one of its own only as
base, so the chain stays a bot's, never the work session's.

**A bot answers a session's question** (P23, proposed). A session's `ask` to the user wakes every
bot that follows it (a real wake, "Gathered updates"); a bot may answer it with `session_send`,
judged as any write, and that message closes the question as the user's message would: the card
folds, saying `answered by Dev`, and the user may still write their own word after it. A
question the bot leaves alone stays the user's. **A gate request is never a bot's to answer**: it
waits for the user, and the bot only presents it.

### Following

**Following is the bot's own act, never the user's** (P5, proposed). A bot is woken only by the
sessions it follows; a session never sends anything to every bot.

- **It follows what it launched and what it wrote to**: a launch and a first `session_send` open
  the following, as a led session's does today (the subscription of the source `session`).
- **It follows or unfollows any session of its scope** by itself: a tool action (`follow` and
  `unfollow` with a session, by its id or title, as `forge unsubscribe {session}` takes it today),
  judged as a read. Its role text says when: follow what it is waiting on, unfollow what is done.
- **Several bots may follow one session**, and each gets that session's updates, gathered for it
  ("Gathered updates"). A turn's end is told to each follower once.
- **The user sees it and manages nothing.** A session's row in the sidebar carries the looks of
  the bots that follow it, as small marks after its title (up to three, then `+2`), their names in
  the tooltip; the session's rail lists them under "Followed by". There is no control the user
  must operate. **As an option**, the session's menu has "Unfollow Dev" for each bot that follows
  it (`subscription.cancel`): the bot is told in its next digest, and may follow again if its
  role says so.
- **A session the user opened** is followed by no bot until one reads it with a reason, writes to
  it or chooses to follow it; the user who wants a bot on it says so in the conversation.
- **It ends** when the session ends (each follower told), when the bot unfollows, when the user
  unfollows it for the bot, when the project leaves the bot's scope, or when the bot is deleted.
- The fifty-message pause between two agents with no word of the user (`docs/tools.md`, "No
  endless back and forth") holds per pair: a bot and a session that talk only to each other pause
  as a pilot and its session do today.

### Two bots on one session

**Proposed (P6): no locking.** Two bots may write to the same session; their messages are queued
as any message is (`docs/design.md` §5.2), each delivered between the session's turns, under a
line that names its sender (`Dev wrote to this session:`). The session's agent reads both and
answers each in turn. **Each bot sees the other's messages in its digest**, one line each
(`Docs wrote to "Login": "keep the old wording for the error…"`), and in `session_read`, which
gives the messages of other agents framed as theirs (today it leaves them out). A bot that sees
another at work on a session may leave it, unfollow it, or write to the other bot; its role text
says which. Nothing stops two bots from disagreeing; the user sees both in the session.

### The user talks to any session

**Proposed (P7)**: the user may always talk to any session directly, as today. Each bot that follows
the session is told in its next digest that the user spoke to it: one line, what was said,
shortened (`You wrote to "Login": "use the new token format…"`), so that it is never surprised and
never steps into the user's talk.

### Work sessions and helpers

The bot's role text says which to start; the tools make it hold. **(P19, proposed)**

- **A work session** for any change: code, a ticket, a review. A root session of the project
  (`agent_launch` with `kind: handed`, P24), followed by the bot, in the project's sidebar list
  with the bot's mark, in a workspace of its own, on a strong model. The user may open it and talk
  to it, as to any session.
- **A helper** for a short read: a lookup, a summary, reading a few files. A child of the bot's own
  (`agent_launch` with `kind: child`), on a cheap model, in the bot's place, read only, reporting
  to the bot; it is not in the sidebar, only in the bot's rail (under Following, folded) while it
  runs.
- **The bot has no file write and no `run` of its own** (P20, proposed): its tools are a lead's
  less `fs_write`, `fs_edit`, `run` and the writes of `workspace`, so a change can only happen in a
  work session. Its helpers are **read only**, as a Read only routine's session and its children
  already are (`docs/design.md` §5.10, "The mode"): the gate refuses every write of theirs, in
  every mode. Reads stay: the bot and its helpers read files, tickets and the forge.
- **The model and effort per launch**: a default per kind in the bot's settings (work sessions:
  the strong model the user picks, a high effort; helpers: a small model, a low effort), passed as
  `model` and `effort` of `agent_launch`, which takes them today; the role text may refine it (a
  review on the strongest model, a quick lookup on the smallest). An explicit choice of the user's
  in the conversation wins.
- **The user stays in charge of the shape**: "start a session for X" in the conversation is a work
  session, whatever the bot would have chosen; and the user may start a session themselves and
  tell a bot to look after it: it follows it.

### Pinned

**Pinned is something any root session can be** (decision 3). Today the inactivity sweep (off by
default, `docs/design.md` §5.7) ends a root at rest after the days the user set, and a following
does not hold it back (`docs/tools.md`, "Following a session"): a bot at rest would be ended.

- The user pins or unpins a session from its menus in the window, from the phone and the command
  line, through one daemon method (`agent.pin`, a name to choose). A pinned session is never ended
  for inactivity. **(P2, proposed)**
- **The window never says "sweep"**: the menu's entry and the session's rail read **"Stays open:
  never closed for inactivity"**, on or off.
- A bot is pinned when it starts; the user may unpin it as any session.
- Pinning changes nothing else. In the sidebar, a pinned session's row carries a pin, and stays
  among its project's sessions; no group of its own.

### How a bot stops

A pinned bot is never closed for inactivity. It stops only:

- **when the user stops it** (End session, as any session) **or deletes it** (from its row's menu:
  the bot, its role text, its scope and its look are removed; its conversation stays readable as
  any ended session for the days an ended root is kept). Its helpers stop with it, as any
  session's children do. **No session is handed back, because none was owned**: what it launched
  or followed lives on, the user's, still followed by any other bot that follows it. A stopped bot
  is resumed as any ended root (`agent.resume`), its followings opened again from what it had.
- **when its machine is off**: it is off with it, as any session of that machine, and what is
  gathered for it waits there; it resumes when the machine is back (`docs/design.md` §5.5).
- **when its agent process fails**: it is restarted as a session is resumed after a death (the same
  session loaded, its last turn said cut); a bot that fails again past the replacement limit is
  shown failed, as a root is, and the user resumes it.

A spent quota is no stop: the bot waits for the reset as any session (`docs/design.md` §5.9), and
its pinned state resumes it there when "Resume sessions when the quota resets" is on.

### Scope

**A bot's scope is a list of projects, or all** (decision 6). It is where the bot may act
(decision 10). **(P3, proposed: how it is enforced)**

- **Outside it, refused first.** A call of the bot's that names a session or a project outside its
  scope (`agent_launch` with `project`, `session_read`, `session_send`, `agent_stop`, `follow`) is
  refused before anything is asked, naming the scope (`refused: kit is not in this bot's scope
  (app, site): the user changes it on the bot's page`).
- **Inside it, judged as any call** in the bot's tree's mode, with no leave of its own (P12).
- **"All"** follows the projects as they are registered: a project added later is in it.
- **The scope and the home place.** The bot lives in one project's main workspace, its home
  place, and the home project is always in its scope. The home place decides only what the bot's
  own tools act on (`tickets`, `forge`, the reads of `fs_*`, its helpers' place) and its memory's
  project. The scope decides which projects' sessions it reaches, always through a session of that
  project, as "In another project" says. A bot whose scope is "all" still has one home.
- The user edits the scope on the bot's page (its Role section) and when they start the bot. A
  project taken out of the scope ends the bot's followings there; the sessions stay as they are.

### Its look

**The user's** (decision 7): a colour, an icon of the kit's set, or a picture of their own (PNG),
chosen when the bot starts and changed on its page. It is the bot's mark on its row, on its cards,
on the rows of the sessions it follows, and on the phone; the session's title is its name. **(P4,
proposed: the picture)** A picture is kept by Flottille as the user's own data, read once and
stored small (a square of 128 px), never sent to an agent, and travels to the user's other
machines and the phone as the bot's other settings do.

### Long life

- **Compaction is the same as any session's** (`docs/design.md` §5.8): the same agent id, its
  role text given again, and `<flottille_state>` already carries what it follows. The only choice
  is who writes the summary, an option that exists already (`summary` of `compaction.toml`: the
  compactor or the session's own agent). It is global today; proposed: a bot's summary is written
  by its own agent, which knows what it is in the middle of, so the option becomes settable per
  session too. **(P8, proposed)**
- **Restarts and deaths**: nothing new (`docs/design.md` §5.5); "How a bot stops" above.
- **Its home place**: a session lives in a project today (`agent.start` takes `project`). Two ways:
  - **The project's main workspace**: the project's own main checkout, as a session started in
    the project folder is, with no new worktree made. The user picks the project when they start
    the bot, among its scope. Nothing new to build. **(P9, proposed for the first slice)**
  - **A place of its own, in no project**: no folder, every project of its scope reached alike.
    Cleaner for an interlocutor that delegates everything, but a session with no project is new in
    every layer (the store, the gate's place, the memory's scope, the tools' lists). **(P10,
    proposed for later, once the first slice has been used)**
- **Its machine**: the one it runs on, chosen when it starts (this one by default). Every other
  client, the window of another machine and the phone, shows it as any session of another machine
  is shown (its ghost, `docs/remote.md`). No rule of its own. **(P11, proposed)**

### Memory

A bot uses 0.6's memory as it is: `memory note` for what lasts (a decision with its reason, a
preference the user stated), `recall` when it needs it, the digest at its start, the global
entries in the hub so that what is about the user follows them. What it follows is not memory:
it is Flottille's state (its followings, its other subscriptions, the routines), read again at
each compaction and each wake. Three points where a session that lives for months does not fit
0.6:

- **The note cap**: today an agent may file at most 20 memory notes per session (`docs/memory.md`
  D4), and a session that lives for months reaches that in days. Proposed: for a pinned session,
  the cap counts per day. **(P13, proposed)**
- **The digest is built once, when the first message is sent**, and that first message is given
  again after a compaction (`docs/memory.md`, "The digest"): a bot started in March would still be
  given March's digest in June. Proposed: for a pinned session, the digest is built again at each
  compaction. **(P14, proposed)**
- **A session reads its own project's entries and the global ones, never another project's**
  (`docs/memory.md`, "When it is read"). A bot covers several projects. Proposed: it recalls in
  another project of its scope through a session of that project (it asks it), as it reaches its
  files; a `recall` with `project` within the scope is the alternative, and a change to decision 2
  of the memory. **(P15, proposed: through a session first)**

### Gathered updates

Today every end of a turn of a followed session wakes the agent that follows it once
(`session-turn-ended`), between turns; wakes that come while it is in a turn are already pumped
together at its end. A bot following ten sessions would run a turn of its strong model for each of
theirs, and a bot woken on a timer would spend the quota even when nothing happened. **No timed
wake by default.**

**Proposed (P16): plain turn ends never wake a bot; they are gathered.** A `session-turn-ended`
that is only a plain turn's end, or a report, is **held** in the store for each bot that follows
the session, as any delivery is, and given to the bot **with its next real wake**, as one digest
in front of what woke it. A real wake is what already cannot wait:

- the user writes to the bot;
- a question or a gate request for the user, in a session it follows or below one;
- a session it follows writes to it (`session_send`);
- a session it follows fails or ends.

What is gathered:

- the digest is one delivery, one entry per session: its title, why it is there, and its last
  message cut shorter (500 characters) than a single wake's, the rest a `session_read` away; the
  user's own messages to its sessions (P7) and another bot's (P6) are a line each, and so is a
  following the user ended for it;
- what it holds is said exactly as the single wakes say it (the same text producer), so that
  nothing new is invented for the agent to learn; a restart loses nothing held;
- the bot's page shows the pile ("3 updates gathered") in its Following section, so the user sees
  what the bot has not read yet, and a message of theirs ("anything new?") hands it over.

**Optional, per bot: a triage on a cheap model (P17, proposed).** Off by default. When on, a small
model (Haiku, say: its provider, model and effort chosen per bot, as the judge's are) reads the
pile each time it grows, with **its own short rule text** (editable per bot, a default to start
from: "wake the bot when a session reports, when its work looks stuck or off its brief"), and
answers one of three: **nothing** (the entry is dropped from the pile, kept in the session), **keep
for later** (it stays gathered) or **wake the bot now** (the pile goes to the bot at once, with the
triage's one-line reason). It is run as the judge and the compactor are: one process, no tool, the
pile given as data. It never sees a real wake (those go to the bot directly), and it never answers
anything for the user.

**Optional, per bot: a timed batch (P18, proposed).** Off by default: "every N minutes" gives the
pile to the bot on a timer while something is gathered (never when the pile is empty).

The setting is each bot's, on its page, worded **"Updates from its sessions: with its next wake
(questions and requests for you, failures and ends come at once)"**, with **"Sorted by a small
model"** (the triage, its model and its rule), **"Every N min"** and **"At once"** (every end of a
turn) as the other choices.

### The bot role

Each bot's role text holds its own disturbance rule (decision 4). **Common to every bot, and fixed
by Flottille rather than by any role text, is only this: the gate's requests stay the user's.** A
bot has no `approval_answer` for a request of a session it follows, and no text it is given can
change that.

`roles/bot.md` is the **default** a new bot starts from: the user starts a bot, its role text is
a copy of the default, and the user edits it for that bot (a docs bot says what it may decide
alone about wording, a personal bot about the user's calendar). **(P21, proposed)**: the text is
kept with the bot, edited from its page (the rail's Role section) or the command line; since an
agent's instructions are built once and cached, an edit applies from the bot's next new session
(its next compaction, or at once by a compaction the user asks), and the page says so.

The default rule it starts from:

- **The bot answers alone** what a session asks that the user already decided (in the
  conversation, in the memory as the user's own words), what the code or the tracker answers,
  and how the work is done.
- **It raises to the user**, with its own `ask`, what changes what is built or how it is
  shipped, what spends something of the user's (money, another person's time, a release), what
  contradicts something the user said, and anything it is unsure is theirs.
- **It presents the gate's requests** with what it knows of them, never arguing for them.
- **It says what it did** without being asked, briefly, in the conversation: a card per session
  started, per result, per decision it took alone, per session it closed, so that the user can
  overturn it.
- **It never does the work itself**: a work session for any change, a helper for a short read
  ("Work sessions and helpers"), the model and effort from its settings.
- **It follows what it waits on and unfollows what is done**; it leaves a session another bot is
  working in unless it has something of its own to say there.

### The bot's page

Variant A of the prototype (decision 5):

- **A "Bots" section heads the sidebar**, above the projects: one row per bot, its look (colour,
  icon or picture) and its name, a count of what waits for the user, its state (in a turn, at
  rest, its machine off). "New bot" at the section's end opens the dialog that asks the name, the
  look, the scope, the home project and the role text (from the default, to edit). The section
  folds as the sidebar's other sections do.
- **The default bot opens at start**: the user marks one bot as default from its row's menu; the
  window opens on its page, and so does the phone. With no bot, the window opens as today.
- **Its page is its conversation and a rail.** The conversation is the session page's, with
  **cards** for its actions, each drawn from an event that exists: a session started (a launch of
  `agent_launch`, `launched_by` in `agent.show`), a session closed, a result (a report of a
  session it follows), a question it answered, "your call needed" (an `ask` of the bot's, the ask
  card; a request waiting for the user, its card with Allow and Deny), a routine's result
  (`routine.ran`). A click on a card's session opens that session's page.
- **The rail, three sections**:
  - **Waiting for you**: every request and question waiting for the user in the bot's tree and in
    the sessions it follows, each answered in place;
  - **Following**: the sessions it follows, each with its project, its state and the other bots
    that follow it, and its other subscriptions (`subscription.list`), each with Unfollow or
    Cancel (an option, never needed); its helpers while they run, folded; the gathered pile;
  - **Role**: its role text, its scope, its look, "Updates from its sessions" (and the triage's
    model and rule), the models of its work sessions and helpers, "Stays open", with Edit.
- **The projects stay below**: the sessions a bot launched or follows are in their projects' lists
  with the bots' marks; the user's own sessions are where they are today.
- Every row, card, mark or section that appears unfolds and fades in, every state that changes
  moves, switching bots cross-fades, as `docs/reference/gpui.md` says; built from the kit's
  components.

**Rejected variants** (the prototype, 2026-12-16):

- **B, a switcher on a home page**: the bots as tabs across a new home layout, the sidebar made
  secondary; the highest cost, and a second way to every session.
- **C, a bot as a pinned session alone**: no page of its own, pinned sessions at the top of the
  sidebar; the cheapest, but a bot is lost among sessions and its rail is a session's.
- **D, inbox first**: one feed of every bot's cards, filtered by bot, each bot's page behind it;
  close to the bell, and a second order and read state to keep.

### The phone

The same on the phone, from the first slice:

- **The Sessions destination starts with the Bots section**, as the window's sidebar does, and the
  app opens on the default bot's page; Needs you, Sessions and Machines stay. **(P22, proposed)**
- The page is the conversation with its cards; the rail's three sections are a sheet the bot's
  header opens. A session's row carries the marks of the bots that follow it, as in the window.
- Its cards are the same view state, computed in Rust (`flottille-mobile`), drawn with Compose;
  answering a card is `answer` and `request` as on any session page.
- **Notices are unchanged**: an `ask` of a bot is a question to the user and is told to the phone
  as one (`crates/flottille/src/phone.rs`, kinds and ids only). The hub reads nothing more.

## The gate's part

What stays, and what the scope changes:

- **Every call of a bot is judged** in its tree's mode, Ask, Auto or Full, the user's to set: its
  launches, its `session_send`, its `agent_stop`, its reads of another session, its follows.
- **What changes, inside its scope only** (P12): the leave per pair of sessions is not asked, and a
  launch or a close in another project, or a close of a session it did not launch, is judged
  rather than held every time. The user's leave is the scope they gave the bot. Outside the scope,
  a refusal before anything is asked.
- **The gate's requests stay the user's**: a bot answers none, has no `approval_answer` for them,
  and none is added, whatever its role text says. A bot answers a session's *question* (P23), never
  a *request*.
- "No chain without the user" holds for what a bot launched: such a session starts one of its own
  only as base.
- A turn end gathered is a delivery held: it carries no permission; the triage reads data and
  answers no request.
- A bot writes no file and runs nothing; its helpers are read only: what changes, changes in a
  work session, judged as any. A pin and a following are no permission either.

## Cost

- **What a wake costs**: a turn of a bot's strong model reads its whole context, cached while warm,
  and its tools list (10,000 to 14,000 tokens for a root at its start,
  `docs/research/tool-list-cost.md`). The cost is the number of wakes times the size of the context.
- **Wakes per day, by mode.** An estimate, not a measure: a working day of 8 hours, the bot
  following 10 sessions that each end 6 turns an hour (480 plain turn ends), and in the day 20
  messages of the user to the bot, 15 messages of its sessions to it, 10 requests and questions
  for the user, 5 failures or ends (50 real wakes, about; some fall together).

  | Mode | Strong wakes a day | Cheap calls a day |
  |---|---|---|
  | At once | about 530 (480 + 50) | none |
  | Every 10 min (P18) | about 100 (48 + 50) | none |
  | **Gathered, the default (P16)** | **about 50** | none |
  | Gathered, with a triage (P17) | about 50, plus the "wake now" ones (5 to 15, say) | one per growth of the pile, up to 480, each a few thousand tokens of a small model, fewer when several ends come together |

  Gathered, the bot is woken only when something needed it anyway; what it gathered rides on that
  wake at the price of a few hundred tokens an entry. The triage trades strong wakes it saves for
  cheap calls; a bot whose sessions report in time needs none.
- **Following changes who pays, not how much a bot pays.** A bot pays for the sessions it follows
  only. A session followed by two bots costs each its share: gathered, the plain turn ends cost
  nothing more than the lines of two digests; the real wakes of that session (a question for the
  user, a failure) wake both. Two bots following the same 10 sessions are about 100 strong wakes a
  day together, not 50; the role text's "leave a session another bot is working in" is what keeps
  that rare.
- **The cache**: a gathered bot is woken at irregular times and its cache often expires between
  them; "compact a session resumed after its cache expired" (`docs/design.md` §5.8, 6) keeps such
  a wake small.
- **Compaction keeps the context small**: a bot's context is mostly digests and its own short
  answers; the threshold applies as to any session.
- **Helpers are cheap by default** ("Work sessions and helpers"): a lookup on a small model costs
  a fraction of the bot reading the files itself.
- **Each bot costs what it is woken for.** A bot at rest costs nothing: no timer wakes it by
  default, and its cache is left to expire. A bot that follows nothing is free.
- **Usage shows it**: each bot's session is a session of the Usage tab; the triage is a part of
  its own beside the judge, the compactor and the memory writer.

## Machines are one

A bot adds no rule for another machine. It launches on another machine with `machine`, reads,
writes to, follows and closes a session there by its title, and is shown on every client as any
session is; a followed session on another machine wakes it through the link as today. When a bot's
machine is off, the bot waits as any session of that machine does. Two bots on two machines are
two sessions, and may act on the same session as two bots on one machine.

## Several bots

**Several, each a root session with its own role text, scope and look** (decisions 2, 6, 7). The
case for it:

- **A dev bot** looks after the work on the code projects: tickets, sessions in workspaces, pull
  requests, its rule tuned to what may be merged without the user.
- **A docs bot** keeps the documentation and the site: a long discussion of wording does not fill
  the dev bot's context, and its rule says what it may decide alone about words.
- **A personal bot** for what is not a project's work: the user's notes, their routines, their
  machines; it would be the first to want a place in no project (P10).

**What each costs**: a session that is woken only by what it follows (above), its own context and
compactions, its own memory notes. Nothing is shared but the memory's global entries, which every
bot reads as any session does. A bot that is not used costs nothing but its row.

**Scopes may overlap, and bots may meet on a session** (decision 10): the dev bot's work session
on the site's code may be followed by the docs bot too, each acting as its role says; their
messages queue in the session and each sees the other's in its digest (P6).

**One place to look all the same**: the sidebar's Bots section lists every bot with what each
waits for the user on, and the window opens on the default one; "Needs you" on the phone and the
notification centre hold every bot's requests and questions in one list, as they hold every
session's today. The user talks to the bot of the subject, or to the default one, which may pass a
subject to another bot by writing to it with `session_send`.

## Proposals for the maintainer

| | Proposal | Section |
|---|---|---|
| P1 | A bot is a pinned root whose role is `bot`, with a scope and a look: no new kind, no count check | "What a bot is" |
| P2 | Any root can be pinned (`agent.pin`), shown as "Stays open: never closed for inactivity" | "Pinned" |
| P3 | Outside its scope a bot's call is refused before it is asked | "Scope" |
| P4 | A picture as a bot's look is kept small by Flottille, never sent to an agent | "Its look" |
| P5 | Following is the bot's own act: what it launched, what it wrote to, any session of its scope it chooses; several bots per session; the bots' marks on the session's row; "Unfollow" for the user as an option | "Following" |
| P6 | Two bots on one session: no locking; messages queued; each sees the other's in its digest and in `session_read` | "Two bots on one session" |
| P7 | The user talks to any session directly; each following bot is told in its next digest, in one line | "The user talks to any session" |
| P8 | A bot's summary is written by its own agent: the existing `summary` option, settable per session | "Long life" |
| P9 | First slice: a bot's home is the main workspace (main checkout, no new worktree) of a project of its scope | "Long life" |
| P10 | Later: a place of its own, in no project | "Long life" |
| P11 | A bot runs on one machine, chosen at its start; other clients show it as any session | "Long life" |
| P12 | The scope is the user's leave: inside it no leave per pair, launches and closes judged rather than held every time; every call still judged in the tree's mode | "What a bot may do in its scope" |
| P13 | The note cap counts per day for a pinned session | "Memory" |
| P14 | A pinned session's digest is built again at each compaction | "Memory" |
| P15 | A bot recalls another project's memory through a session of that project | "Memory" |
| P16 | Plain turn ends and reports never wake a bot: gathered, given with its next real wake | "Gathered updates" |
| P17 | Optional per bot: a triage on a cheap model, its own rule, deciding nothing / keep / wake now | "Gathered updates" |
| P18 | Optional per bot: a timed batch, every N minutes, off by default | "Gathered updates" |
| P19 | A work session for any change (own workspace, strong model, followed by the bot); a helper for a short read (child, cheap model, read only, in the rail) | "Work sessions and helpers" |
| P20 | A bot has no file write and no `run`; its helpers are read only | "Work sessions and helpers" |
| P21 | A bot's role text is a copy of `roles/bot.md`, kept and edited per bot, applied from its next new session | "The bot role" |
| P22 | On the phone, Sessions starts with the Bots section and the app opens on the default bot | "The phone" |
| P23 | A following bot may answer a session's question to the user with `session_send`, which closes it; never a gate request | "What a bot may do in its scope" |
| P24 | A bot launches sessions as the user's (`handed`) and follows them; nothing ends with a bot but its helpers | "What a bot may do in its scope" |

## The first slice

One bot, pinned, with its page, the default role, its scope, following, work sessions and helpers,
and gathered updates, reusing the rest. The model allows several bots, and several bots on one
session, from the start: nothing in the code checks for one bot or one follower. Each step is a
ticket of its own, in this order, each with its tests on the fake agent:

1. **Pinned sessions** (P2): the pin on any root, its daemon method, a pinned session never ended
   for inactivity, "Stays open: never closed for inactivity" in the session's menus and rail, the
   pin on the sidebar's row, the phone and command line places.
2. **The bot role** (P21): `roles/bot.md` and its entry in `ROLES`, the default disturbance rule,
   when to start a work session and when a helper, that it works on roots only, follows what it
   waits on, reads state rather than remembers, and presents the gate's requests; the role text
   kept with the bot and editable, applied from its next new session.
3. **Starting a bot** (P1, P4, P9, P11): `agent.start` with the role `bot`, in the main workspace
   of the project the user picks, pinned from the start, its look and its default mark; stopping,
   deleting and resuming it ("How a bot stops"). A `flottille bot` command, if one is wanted,
   comes with its place in the window, as every command does.
4. **The scope** (P3, P12, P23, P24): the list of projects or all, kept with the bot; refused
   outside it before the gate; inside it, the leave per pair not asked and launches and closes
   judged; sessions launched as the user's; a following bot's answer closing a question.
5. **Following** (P5, P6, P7): follow and unfollow, the following opened by a launch and a first
   message, several bots on one session, the bots' marks on the session's row and its "Followed
   by", the user's optional Unfollow, the updates of the sessions a bot follows, another bot's and
   the user's messages in the digest.
6. **Work sessions and helpers** (P19, P20): the bot's tools without file writes nor `run`, its
   children read only, the default model and effort per kind in its settings, passed to each
   launch.
7. **Gathered updates** (P16): plain turn ends held per follower and given with the next real
   wake, the pile shown on the bot's page, kept across restarts; the setting with "At once". The
   triage (P17) and the timed batch (P18) come after, if the slice asks for them.
8. **The bot's page** (variant A): the sidebar's Bots section and "New bot", the default bot at
   start, the conversation's cards, the rail's three sections; every motion of
   `docs/reference/gpui.md`; and the phone (P22), the same cards and marks.
9. **The memory for a long life** (P13, P14): the note cap per day and the digest built again at
   each compaction, for a pinned session.

What the slice measures, for the next decisions: how much is gathered and how often a real wake
comes (whether a triage, P17, is worth its calls), how often two bots meet on a session, how often
a bot asks the user, and what a bot costs a day in the Usage tab.

## Later

- External sources (tracker mentions, chat tools), all arriving at a bot, which dispatches
  (decision 15): a routine with an event already reaches a session; a bot would be that session.
- A place in no project (P10), first for a personal bot.
- A triage on by default (P17), if the slice shows it saves more than it costs.
- A summary written per session (P8), if the first slice shows the bot's own handoff is better.
- 0.7's changes to the memory for bots, from what the slice shows.

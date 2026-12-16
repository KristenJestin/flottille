# Bots: interlocutors over the sessions

Research for #1895, milestone `v0.7 - Bot`. **No code in it.** It is the design to agree on
before any code: what the maintainer decided (2026-12-14 and after), what Flottille already has
that a bot is made of, what is new, and a first slice to build and try. Everything that is not
one of the maintainer's decisions is a **proposal**, numbered **P1** to **P16** in "Proposals for
the maintainer" so that an answer can name it, and marked **(P<n>, proposed)** where the text
says it. Nothing here is decided by this note.

## In short

- **A bot is the user's conversation over the sessions.** The user asks it; it starts and pilots
  the sessions, talks to them itself, answers what it can, and brings the user only what must be
  theirs. The user can still open a session directly: a bot is the default way in, not the only
  one.
- **Several bots, each with its own role**: a dev bot, a docs bot, a personal one. The home page
  lists them, and the one the user marks as default opens first, so there is still one place to
  look.
- **A bot is a session, not a second system.** It is a root session, pinned, with a role text of
  its own and batched wakes. Everything it does goes through what a lead already does:
  `agent_launch` with `kind: led`, `session_send`, `session_read`, the `session-turn-ended` wakes,
  subscriptions, routines, the gate. Very little is new.
- **What is new**: **pinning** (any session can be pinned, so the sweep never ends it), the
  **bot role** (a default text each bot starts from and edits), **batched wakes** (one digest per
  batch instead of a turn per led session's turn), **the home page** that lists the bots and opens
  on the default one's conversation, with its actions as cards, and the same on the phone.
- **Its memory is Flottille's own** (`docs/memory.md`), taken as 0.6 built it; a bot reads the
  real state (sessions, tickets, Progress) rather than remembering it. Where 0.6's memory does not
  fit a session that lives for months, this note says where, and proposes; 0.7 may change it.
- **The gate loosens nothing.** A bot presents the user's requests; it never answers them, and it
  has no tool for it. That is the one rule common to every bot.
- **First slice**: one bot, pinned, with its home page, the default role and batched wakes, in a
  project's main workspace, reusing the rest. Nothing in it limits the user to one bot. Seven
  steps, at the end.

## Decided (maintainer)

From #1895 (2026-12-14) and the maintainer's answers to this note's first version (2026-12-16):

1. **A bot is the user's interlocutor.** It talks to the sessions itself and launches new ones.
2. **Several bots, not one** (2026-12-16; it replaced the first version's "one per user"). The user
   may have several bots, each a root session with its own role text. Only one would be a bad
   idea.
3. **Pinned is something a session can be** (2026-12-16). The user can pin a session so that the
   inactivity sweep never ends it; a bot is pinned, and the user may pin any session the same way.
4. **The disturbance rule is per bot** (2026-12-16). Each bot's role text holds its own rule; what
   is common to all and fixed by Flottille is only that the gate's requests stay the user's.
   `roles/bot.md` is a default role text a new bot starts from, editable per bot.
5. **Its memory is Flottille's own.** The product lives without any outside memory tool. 0.6's
   memory (#677, #938) is the app's base memory, not built for the bot nor aimed at it
   (`docs/memory.md`, decision 4); 0.7 may take it as it is, improve it or change it. A bot keeps
   what lasts (what it follows, the user's preferences, decisions taken) outside its conversation,
   compacts regularly, and reads the real state from Flottille rather than remembering it.
6. **A rendering of its own**: a home page that is the user's conversation with it, its actions as
   cards (a session started, a result, "your call needed"); the sidebar stays, secondary, as the
   place to dig in.
7. **A rule for disturbing the user**: a bot answers alone what it can and raises only what must be
   the user's. The gate's requests stay the user's: a bot presents them, never approves in their
   place.
8. **Cost**: wakes are batched (a digest per batch rather than a turn per led session's turn),
   possibly a cheaper model to sort and the strong one to decide.
9. **Inputs**: the phone from the start (it is the same conversation, on the phone); external
   sources (tracker mentions, chat tools) later, all arriving at a bot, which dispatches.
10. **Both ways in**: the user keeps opening sessions directly; a bot is the default way in. A
    transition, not a switch.

## What exists and is reused

Every line here is built and documented; a bot adds no second path for any of it.

| A bot needs | What Flottille has | Where |
|---|---|---|
| To start a session for a piece of work | `agent_launch {kind: "led", title, brief, workspace? \| new_workspace?, project?, machine?}`: a real session the user sees under its pilot, in its own workspace or `main`, judged as a write | `docs/tools.md`, "Sessions an agent starts"; `crates/flottille/src/launches.rs` |
| To hear each session | The following: a `session-turn-ended` delivery at each end of a led session's turn, with why (asked, reported, failed, ended), its last message cut at 2,000 characters, its open questions and the requests waiting for the user | `docs/tools.md`, "Following a session"; `crates/flottille/src/subscriptions.rs` (`TURN_ENDED`) |
| To talk to a session | `session_send` (judged as a write; a session it started needs no leave within its project) and the answers back the same way | `docs/tools.md`, "Sessions that talk to each other" |
| To read a session | `session_read`, a page at a time, framed as data, its open questions first | `docs/tools.md`, "Sessions that read each other"; `crates/flottille/src/session_read.rs` |
| To end a session | `agent_stop` on a led session it leads (judged); any other is held for the user every time | `docs/tools.md`, "Ending another session" |
| To answer a session's question | A led session's `ask` goes to its pilot; the pilot answers with `session_send` or relays with its own `ask` | `docs/tools.md`, "Where a question goes" |
| To ask the user | A root's `ask` goes to the user: the ask card, the inbox, `agent.answer` | `docs/tools.md`, "Answering an ask" |
| To wait on the outside | `forge subscribe`, `tickets subscribe`, `wake`, automatic subscriptions | `docs/design.md` §5.6 |
| Work that starts by itself | Routines, with `routine` for an agent and their result rung to the user | `docs/design.md` §5.10, `docs/tools.md` "Routines" |
| Not to be woken in loops | The following pauses after fifty messages between pilot and session without the user | `docs/tools.md`, "No endless back and forth" |
| A quiet tree costs little | `children-status` with an interval that doubles while nothing changes | `docs/design.md` §5.4 |
| A long life | Compaction by the compactor or the agent's own handoff (`summary` of `compaction.toml`), same agent id, `<flottille_state>` with its children, subscriptions and runs; compaction before the cache expires | `docs/design.md` §5.8; `crates/flottille/src/compaction.rs` |
| Surviving restarts and deaths | A restart resumes every session as it was; a death loads the same session; nothing delivered twice | `docs/design.md` §5.5 |
| A spent quota | The session waits for its reset and may resume at it | `docs/design.md` §5.9 |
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

**The smallest model: a bot is a pinned root session whose role is `bot`.** No flag of its own,
no new kind of agent, no count: the user may start as many as they want, and nothing in the code
checks for one. **(P1, proposed)** What makes a bot different from any session is only:

- **its role text**: the bot role, started from the default `roles/bot.md` and edited per bot
  ("The bot role");
- **pinned**: the sweep never ends it ("Pinned", below), which any session may also be;
- **batched wakes**: its followings wake it by digest, not at each end of a turn ("Batched
  wakes");
- **its page**: it is listed on the home page, and its actions are drawn as cards ("The home
  page");
- **the memory points** of a session that lives for months ("Memory").

Everything else is any root's: it is started, resumed, stopped, judged and compacted as one.

### Pinned

**Pinned is something any root session can be** (decision 3). Today the inactivity sweep (off by
default, `docs/design.md` §5.7) ends a root at rest after the days the user set, and a following
does not hold it back (`docs/tools.md`, "Following a session"): a bot at rest would be ended, and
its led sessions with it.

- The user pins or unpins a session from its menus in the window, from the phone and the command
  line, through one daemon method (`agent.pin`, a name to choose). The sweep never ends a pinned
  session. **(P2, proposed)**
- A bot is pinned when it starts; the user may unpin it as any session.
- Pinning changes nothing else: ending a pinned session is the user's, with the one confirmation
  that lists every led session that ends with it (`agent.ending`; a pilot's end ends its sessions,
  `docs/tools.md`, "The pilot ends").
- In the sidebar, a pinned session's row carries a pin, and stays among its project's sessions;
  no group of its own.

### Long life

- **Compaction is the same as any session's** (`docs/design.md` §5.8): the same agent id, its
  role text given again, and `<flottille_state>` already carries what it follows. The only choice
  is who writes the summary, an option that exists already (`summary` of `compaction.toml`: the
  compactor or the session's own agent). It is global today; proposed: a bot's summary is written
  by its own agent, which knows what it is in the middle of, so the option becomes settable per
  session too. **(P3, proposed)**
- **Restarts and deaths**: nothing new (`docs/design.md` §5.5).
- **Its place**: a session lives in a project today (`agent.start` takes `project`), and the
  project decides its tools (`tickets`, `forge`, `fs_*`, `run`) and its memory. Two ways:
  - **The project's main workspace**: the project's own main checkout, as a session started in
    the project folder is, with no new worktree made. The user picks the project when they start
    the bot; each bot may pick another. Nothing new to build; the bot's own `tickets` and `forge`
    are that project's; other projects are reached as any lead reaches them, each launch held for
    the user. **(P4, proposed for the first slice)**
  - **A place of its own, in no project**: no folder, no `fs_*`, no `run`, every project reached
    alike. Cleaner for an interlocutor that delegates everything, but a session with no project
    is new in every layer (the store, the gate's place, the memory's scope, the tools' lists).
    **(P5, proposed for later, once the first slice has been used)**
- **Its machine**: the one it runs on, chosen when it starts (this one by default). Every other
  client, the window of another machine and the phone, shows it as any session of another machine
  is shown (its ghost, `docs/remote.md`). When that machine is off, the bot is off, as any session
  of it; what waits for it waits on the machine that sends it. No rule of its own. **(P6,
  proposed)**

### Reach across projects

Where a bot meets the gate. Today a lead's tools act on its own project; another project is
reached by a session of that project, and **each launch there is held for the user every time**,
in every mode, Full included; the first `session_send` or `session_read` across projects asks a
leave once per pair (`docs/tools.md`, "In another project").

**Proposed: keep it as it is (P7).** The held launch is shown in the bot's conversation as a card
("Start a session in kit: Make the fonts settable · Allow · Deny"), answered by one click, through
the same `approval.approve`/`approval.deny`. The user's "yes, go" written in the conversation is
not the answer: the request is the gate's, and stays the user's. A standing leave ("this bot may
start sessions in any project") would loosen the gate, and is not proposed here; if the
maintainer wants it, it is a gate change of its own, decided apart.

### Memory

A bot uses 0.6's memory as it is: `memory note` for what lasts (a decision with its reason, a
preference the user stated), `recall` when it needs it, the digest at its start, the global
entries in the hub so that what is about the user follows them. What it follows is not memory:
it is Flottille's state (its subscriptions, its led sessions, the routines), read again at each
compaction and each wake. Three points where a session that lives for months does not fit 0.6:

- **The note cap**: today an agent may file at most 20 memory notes per session (`docs/memory.md`
  D4), and a session that lives for months reaches that in days. Proposed: for a pinned session,
  the cap counts per day. **(P8, proposed)**
- **The digest is built once, when the first message is sent**, and that first message is given
  again after a compaction (`docs/memory.md`, "The digest"): a bot started in March would still be
  given March's digest in June. Proposed: for a pinned session, the digest is built again at each
  compaction. **(P9, proposed)**
- **A session reads its own project's entries and the global ones, never another project's**
  (`docs/memory.md`, "When it is read"). A bot pilots several projects. Proposed: it recalls in
  another project through a session of that project (it asks it), as it reaches its files; a
  `recall` with `project` for a bot is the alternative, and a change to decision 2 of the
  memory. **(P10, proposed: through a session first)**

### Batched wakes

Today every end of a turn of a led session wakes its pilot once (`session-turn-ended`), between
turns; wakes that come while the pilot is in a turn are already pumped together at its end. With
ten led sessions a bot would run a turn for each of theirs.

**Proposed (P11)**: for a bot, a `session-turn-ended` that is only a plain turn's end or a report
is **held** in the store, as any delivery is, and given as **one digest** when the batch closes:

- the batch closes after a delay (10 minutes by default, a setting of each bot), or at once when
  something comes that cannot wait: a question to the bot (`ask` of a led session), a request
  waiting for the user, a failure or an end, a message of the user;
- the digest is one delivery, one entry per session: its title, why it woke the bot, and its last
  message cut shorter (500 characters) than a single wake's, the rest a `session_read` away;
- what it holds is said exactly as the single wakes say it (the same text producer), so that
  nothing new is invented for the agent to learn; a restart loses nothing held.

**A cheaper model to sort (P12, proposed for after the first slice)**: before the strong model
wakes, a small one (run as the judge and the compactor are, one process, no tool) reads the
batch and says, per entry, "decide now", "can wait for the next digest" or "nothing to do". It
never drops a question, a request for the user, a failure or an end: those always reach the bot.
It costs a small model's call per batch and saves a strong turn for each batch it finds empty.
Measured first: the first slice counts how many digests end in no action before this is built.

### The bot role

Each bot's role text holds its own disturbance rule (decision 4). **Common to every bot, and fixed
by Flottille rather than by any role text, is only this: the gate's requests stay the user's.** A
bot has no `approval_answer` for a led session's request (it has none today: "The pilot is told,
it does not answer"), and no text it is given can change that.

`roles/bot.md` is the **default** a new bot starts from: the user starts a bot, its role text is
a copy of the default, and the user edits it for that bot (a docs bot says what it may decide
alone about wording, a personal bot about the user's calendar). **(P13, proposed)**: the text is
kept with the bot, edited from its page or the command line; since an agent's instructions are
built once and cached, an edit applies from the bot's next new session (its next compaction, or at
once by a compaction the user asks), and the page says so.

The default rule it starts from:

- **The bot answers alone** what a session asks that the user already decided (in the
  conversation, in the memory as the user's own words), what the code or the tracker answers,
  and how the work is done.
- **It raises to the user**, with its own `ask`, what changes what is built or how it is
  shipped, what spends something of the user's (money, another person's time, a release), what
  contradicts something the user said, and anything it is unsure is theirs.
- **It presents the gate's requests** with what it knows of them, never arguing for them.
- **It says what it did** without being asked, briefly, in the conversation: a card per session
  started, per result, per decision it took alone, so that the user can overturn it.

### The home page

The window opens on the home page (decision 6):

- **The bots, listed**, each with its title, what it waits for the user on (a count) and its last
  activity; a click opens its conversation. **The one the user marks as default opens first**, and
  a new conversation the user starts from the home page goes to it. **(P14, proposed)**
- **A bot's conversation** is the session page of that bot, with **cards** for its actions, each
  drawn from an event that exists: a session started (a launch of `agent_launch`, `launched_by` in
  `agent.show`), a result (a led session's report), "your call needed" (an `ask` of the bot's, the
  ask card; a request waiting for the user, its card with Allow and Deny), a routine's result
  (`routine.ran`). A click on a card's session opens that session's page.
- **The rail**: what the bot follows now (its subscriptions, `subscription.list`, each led
  session's line with its state), and "Waiting for you" (every request and question waiting for
  the user in the bot's tree and its led sessions). **(P15, proposed)**
- **The sidebar stays**, secondary: each bot's led sessions are under it, folded, as sessions an
  agent launched already are; the user's own sessions are where they are today.
- Every card or bot that appears unfolds and fades in, every state that changes moves, switching
  bots cross-fades, as `docs/reference/gpui.md` says; built from the kit's components.

### The phone

The same home page on the phone, from the first slice:

- **Bots is the app's first destination**, before Needs you, Sessions and Machines (a fourth of
  the bottom bar): it opens on the default bot's conversation, and the list of bots is one tap
  away, as on the window's home page. **(P16, proposed)**
- Its cards are the same view state, computed in Rust (`flottille-mobile`), drawn with Compose;
  answering a card is `answer` and `request` as on any session page.
- **Notices are unchanged**: an `ask` of a bot is a question to the user and is told to the phone
  as one (`crates/flottille/src/phone.rs`, kinds and ids only). The hub reads nothing more.

## The gate's part

Nothing is loosened:

- A bot is a root in its tree's mode, Ask, Auto or Full, the user's to set; its launches, its
  `session_send`, its `agent_stop` and its reads of another session are judged as any lead's.
- A launch in another project is held for the user every time; a first message or read across
  projects asks the leave once per pair; ending a session it does not lead is held every time.
  Two bots are two sessions: one writing to the other asks the leave as any pair does.
- "No chain without the user" holds: a session a bot launched starts one only as base.
- A bot answers no request of the user's: no `approval_answer` for them, and none is added, whatever
  its role text says.
- A batch held is a delivery held: it carries no permission. A pin is no permission either.

## Cost

- **What a wake costs**: a turn of a bot reads its whole context, cached while warm, and its
  tools list (10,000 to 14,000 tokens for a root at its start, `docs/research/tool-list-cost.md`).
  The cost is the number of wakes times the size of the context.
- **Batching divides the number of wakes**: ten led sessions each ending six turns an hour make
  sixty wakes an hour unbatched; with a 10-minute batch, at most six, plus the urgent ones. The
  delay is set against the provider's cache lifetime (`docs/agents.md`, "The prompt cache's
  lifetime"): under it, each digest finds the cache warm.
- **Compaction keeps the context small**: a bot's context is mostly digests and its own short
  answers; the threshold and "compact before the cache expires" (`docs/design.md` §5.8) apply.
- **Each bot costs what it is woken for.** A bot at rest with nothing to follow costs nothing:
  no timer wakes it, and its cache is left to expire. Several bots cost the sum of their wakes,
  not more; a bot that follows nothing is free.
- **A sorter (P12)** adds a small model's call per batch and saves strong turns; it is built only
  if the first slice shows enough empty digests.
- **Usage shows it**: each bot's session is a session of the Usage tab; the sorter, when built, is
  a part of its own beside the judge, the compactor and the memory writer.

## Machines are one

A bot adds no rule for another machine. It launches on another machine with `machine`, reads and
writes to a session there by its title, and is shown on every client as any session is; a led
session on another machine wakes it through the link as today. When a bot's machine is off, the
bot waits as any session of that machine does. Two bots on two machines are two sessions.

## Several bots

**Several, each a root session with its own role text** (decision 2). The case for it:

- **A dev bot** pilots the work on the code: tickets, sessions in workspaces, pull requests, its
  rule tuned to what may be merged without the user.
- **A docs bot** keeps the documentation and the site: a long discussion of wording does not fill
  the dev bot's context, and its rule says what it may decide alone about words.
- **A personal bot** for what is not a project's work: the user's notes, their routines, their
  machines; it would be the first to want a place in no project (P5).

**What each costs**: a session that is woken only by what it follows (above), its own context and
compactions, its own memory notes. Nothing is shared but the memory's global entries, which every
bot reads as any session does. A bot that is not used costs nothing but its row.

**One place to look all the same**: the home page lists every bot with what each waits for the
user on, and opens on the default one (P14); "Needs you" on the phone and the notification centre
hold every bot's requests and questions in one list, as they hold every session's today. The user
talks to the bot of the subject, or to the default one, which may hand a subject to another bot by
writing to it with `session_send` (the leave asked once per pair).

## Proposals for the maintainer

| | Proposal | Section |
|---|---|---|
| P1 | A bot is a pinned root whose role is `bot`: no flag, no kind, no count check | "What a bot is" |
| P2 | Any root can be pinned (`agent.pin`); the sweep never ends a pinned session | "Pinned" |
| P3 | A bot's summary is written by its own agent: the existing `summary` option, settable per session | "Long life" |
| P4 | First slice: a bot lives in the project's main workspace (its main checkout, no new worktree), the project picked per bot | "Long life" |
| P5 | Later: a place of its own, in no project | "Long life" |
| P6 | A bot runs on one machine, chosen at its start; other clients show it as any session | "Long life" |
| P7 | Launches in another project stay held every time, shown as a card in the conversation | "Reach across projects" |
| P8 | The note cap counts per day for a pinned session | "Memory" |
| P9 | A pinned session's digest is built again at each compaction | "Memory" |
| P10 | A bot recalls another project's memory through a session of that project | "Memory" |
| P11 | Plain turn ends and reports are held and given as one digest; urgent ones close the batch | "Batched wakes" |
| P12 | A small model sorts each batch, after the first slice and only if measured worth it | "Batched wakes" |
| P13 | A bot's role text is a copy of `roles/bot.md`, kept and edited per bot, applied from its next new session | "The bot role" |
| P14 | The home page lists the bots; the one the user marks as default opens first | "The home page" |
| P15 | A bot's rail: what it follows and "Waiting for you" | "The home page" |
| P16 | On the phone, Bots is the first destination, opening on the default bot | "The phone" |

## The first slice

One bot, pinned, with its home page, the default role and batched wakes, reusing the rest. The
model allows several bots from the start: nothing in the code checks for one, and a second bot is
started the same way. Each step is a ticket of its own, in this order, each with its tests on the
fake agent:

1. **Pinned sessions** (P2): the pin on any root, its daemon method, the sweep that spares it, the
   pin in the sidebar's row and the session's menus, the window, phone and command line places.
2. **The bot role** (P13): `roles/bot.md` and its entry in `ROLES`, the default disturbance rule,
   how it pilots (led sessions, one task each, the brief), that it reads state rather than
   remembers, that it presents the gate's requests; the role text kept with the bot and editable,
   applied from its next new session. A lead's tools, nothing more.
3. **Starting a bot** (P1, P4, P6): `agent.start` with the role `bot`, in the main workspace of
   the project the user picks, pinned from the start; End asks with the confirmation that lists
   its led sessions. A `flottille bot` command, if one is wanted, comes with its place in the
   window, as every command does.
4. **Batched wakes** (P11): the batch for a bot's followings, its delay as a setting of each bot,
   what closes it, the digest delivery, kept across restarts.
5. **The home page** (P14, P15): the list of bots, the default one, its conversation with the
   cards, the rail's two sections, the held launches of another project as cards (P7); every
   motion of `docs/reference/gpui.md`.
6. **The phone** (P16): Bots as the app's first destination, the same cards.
7. **The memory for a long life** (P8, P9): the note cap per day and the digest built again at
   each compaction, for a pinned session.

What the slice measures, for the next decisions: how many digests end with no action (P12), how
often a bot asks the user, and what a bot costs a day in the Usage tab.

## Later

- External sources (tracker mentions, chat tools), all arriving at a bot, which dispatches
  (decision 9): a routine with an event already reaches a session; a bot would be that session.
- A place in no project (P5), first for a personal bot.
- The sorter (P12).
- A summary written per session (P3), if the first slice shows the bot's own handoff is better.
- 0.7's changes to the memory for bots, from what the slice shows.

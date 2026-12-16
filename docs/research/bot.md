# One interlocutor: a bot over the sessions

Research for #1895, milestone `v0.7 - Bot`. **No code in it.** It is the design to agree on
before any code: what the maintainer decided (2026-12-14 and after), what Flottille already has
that the bot is made of, what is new, and a first slice to build and try. Everything that is not
one of the maintainer's decisions is a **proposal**, numbered **P1** to **P15** in "Proposals for
the maintainer" so that an answer can name it, and marked **(P<n>, proposed)** where the text
says it. Nothing here is decided by this note.

## In short

- **One bot, the user's single conversation.** The user asks it; it starts and pilots the
  sessions, talks to them itself, answers what it can, and brings the user only what must be
  theirs. The user can still open a session directly: the bot is the default way in, not the
  only one.
- **It is a session, not a second system.** The bot is a root session with a role of its own,
  pinned, that never ends by itself. Everything it does goes through what a lead already does:
  `agent_launch` with `kind: led`, `session_send`, `session_read`, the `session-turn-ended` wakes,
  subscriptions, routines, the gate. Very little is new.
- **What is new**: its identity and long life (one per user, pinned, kept across compactions and
  restarts), **batched wakes** (one digest per batch instead of a turn per led session's turn),
  **a rule for disturbing the user** in its role text, **a home page** that is the conversation
  with its actions as cards, and the bot's conversation as the first screen of the phone.
- **Its memory is Flottille's own** (`docs/memory.md`), taken as 0.6 built it; the bot reads the
  real state (sessions, tickets, Progress) rather than remembering it. Where 0.6's memory does not
  fit a session that lives for months, this note says where, and proposes; 0.7 may change it.
- **The gate loosens nothing.** The bot presents the user's requests; it never answers them, and
  it has no tool for it.
- **First slice**: a pinned bot session with its home page, its role's instructions and batched
  wakes, on one project's `main`, reusing the rest. Seven steps, at the end.

## Decided (maintainer)

From #1895 (2026-12-14) and the maintainer's direction since:

1. **One single interlocutor.** The user talks to one bot. It talks to the sessions itself and
   launches new ones.
2. **Its memory is Flottille's own.** The product lives without any outside memory tool. 0.6's
   memory (#677, #938) is the app's base memory, not built for the bot nor aimed at it
   (`docs/memory.md`, decision 4); 0.7 may take it as it is, improve it or change it. The bot keeps
   what lasts (what it follows, the user's preferences, decisions taken) outside its conversation,
   compacts regularly, and reads the real state from Flottille rather than remembering it.
3. **A rendering of its own**: a home page that is the user's conversation with it, its actions as
   cards (a session started, a result, "your call needed"); the sidebar stays, secondary, as the
   place to dig in.
4. **A rule for disturbing the user**: the bot answers alone what it can and raises only what must
   be the user's. The gate's requests stay the user's: the bot presents them, never approves in
   their place.
5. **Cost**: wakes are batched (a digest per batch rather than a turn per led session's turn),
   possibly a cheaper model to sort and the strong one to decide.
6. **Inputs**: the phone from the start (it is the same conversation, on the phone); external
   sources (tracker mentions, chat tools) later, all arriving at the bot, which dispatches.
7. **Both ways in**: the user keeps opening sessions directly; the bot is the default way in. A
   transition, not a switch.

## What exists and is reused

Every line here is built and documented; the bot adds no second path for any of it.

| The bot needs | What Flottille has | Where |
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
| A long life | Compaction by the compactor or the agent's own handoff, same agent id, `<flottille_state>` with its children, subscriptions and runs; compaction before the cache expires | `docs/design.md` §5.8; `crates/flottille/src/compaction.rs` |
| Surviving restarts and deaths | A restart resumes every session as it was; a death loads the same session; nothing delivered twice | `docs/design.md` §5.5 |
| Not ended by the sweep | The inactivity sweep never ends a session with a subscription or anything pending in its tree | `docs/design.md` §5.7 |
| A spent quota | The session waits for its reset and may resume at it | `docs/design.md` §5.9 |
| Memory | `memory {note, recall, show, types}`, the start digest, the global entries in the hub | `docs/memory.md`; `crates/flottille/src/memory*.rs`, `memory_tool.rs` |
| Other projects | `agent_launch` and `session_send`/`session_read` with `project`, held for the user | `docs/tools.md`, "In another project" |
| Other machines | `agent_launch` with `machine`; every tree tool reaches a session of another machine as one of this machine | `docs/tools.md`, "The tree's tools"; `docs/remote.md`, "Machines are one" |
| The tickets and their state | `tickets` (with `progress`), `forge`, the project's Progress page | `docs/tickets.md`, "Progress" |
| What waits for the user | The notification centre (`notifications.list`), the inbox (`inbox.list`), the session page's "Waiting for you", the following's "Waits for you" line | `docs/design.md` §10, §5.6 |
| The phone | The Android app: Needs you, Sessions, Machines; the session page with the conversation live, the ask card and the requests; notices through the hub (kinds and ids only) | `docs/remote.md`, "The Android app", "Notifications"; `crates/flottille-mobile`, `crates/flottille/src/phone.rs` |
| A role's text | Roles are data: a template of `crates/flottille/roles/` and a few flags | `crates/flottille/src/roles.rs` (`ROLES`) |

The pilot door (`flottille mcp`, `crates/flottille/src/pilot.rs`) is how an agent **outside**
Flottille drives it today, and is how the maintainer works now. The bot is the same job done
**inside**: in bare mode, under the gate, with the deliveries instead of polling. The pilot door
stays as it is.

## What is new

### Identity and long life

- **One bot per user**, a root session marked as the bot. A flag of the session, not a new kind
  of agent: it is started, resumed, compacted and stopped as any root. **(P1, proposed)**
- **Pinned**: it never ends by itself. The inactivity sweep (off by default) would end it as any
  root at rest, since a following does not hold it back (`docs/tools.md`, "Following a session"):
  the bot is spared. Ending it is the user's alone, with the one
  confirmation that lists every led session that ends with it (`agent.ending`): a pilot's end
  ends its sessions (`docs/tools.md`, "The pilot ends"). **(P2, proposed)**
- **Across compactions**: the same agent id, its brief (the role text) given again, and
  `<flottille_state>` already carries what it follows. Its own handoff (`summary` set to the
  session's own agent, `docs/design.md` §5.8, 7) fits the bot better than the compactor's summary:
  it knows what it is in the middle of. **(P3, proposed)**
- **Across restarts and deaths**: nothing new (`docs/design.md` §5.5).
- **Its place**: a session lives in a project today (`agent.start` takes `project`), and the
  project decides its tools (`tickets`, `forge`, `fs_*`, `run`) and its memory. Two ways:
  - **`main` of a project the user picks** when they start the bot (their main one). Nothing new
    to build; the bot's own `tickets` and `forge` are that project's; other projects are reached
    as any lead reaches them, each launch held for the user. **(P4, proposed for the first slice)**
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

The one place where a single interlocutor meets the gate. Today a lead's tools act on its own
project; another project is reached by a session of that project, and **each launch there is held
for the user every time**, in every mode, Full included; the first `session_send` or
`session_read` across projects asks a leave once per pair (`docs/tools.md`, "In another project").

**Proposed: keep it as it is (P7).** The held launch is shown in the bot's conversation as a card
("Start a session in kit: Make the fonts settable · Allow · Deny"), answered by one click, through
the same `approval.approve`/`approval.deny`. The user's "yes, go" written in the conversation is
not the answer: the request is the gate's, and stays the user's. A standing leave ("the bot may
start sessions in any project") would loosen the gate, and is not proposed here; if the maintainer
wants it, it is a gate change of its own, decided apart.

### Memory

The bot uses 0.6's memory as it is: `memory note` for what lasts (a decision with its reason, a
preference the user stated), `recall` when it needs it, the digest at its start, the global
entries in the hub so that what is about the user follows them. What it follows is not memory:
it is Flottille's state (its subscriptions, its led sessions, the routines), read again at each
compaction and each wake. Three points where a session that lives for months does not fit 0.6:

- **The note cap is per session** (20 notes, `docs/memory.md` D4): the bot would reach it in a few
  days. Proposed: the cap counts per day for the bot. **(P8, proposed)**
- **The digest is built once, when the first message is sent**, and that first message is given
  again after a compaction (`docs/memory.md`, "The digest"): a bot started in March would still be
  given March's digest in June. Proposed: for the bot, the digest is built again at each
  compaction. **(P9, proposed)**
- **A session reads its own project's entries and the global ones, never another project's**
  (`docs/memory.md`, "When it is read"). The bot pilots every project. Proposed: the bot recalls
  in another project through a session of that project (it asks it), as it reaches its files; a
  `recall` with `project` for the bot alone is the alternative, and a change to decision 2 of the
  memory. **(P10, proposed: through a session first)**

### Batched wakes

Today every end of a turn of a led session wakes its pilot once (`session-turn-ended`), between
turns; wakes that come while the pilot is in a turn are already pumped together at its end. With
ten led sessions the bot would run a turn for each of theirs.

**Proposed (P11)**: for the bot, a `session-turn-ended` that is only a plain turn's end or a
report is **held** in the store, as any delivery is, and given as **one digest** when the batch
closes:

- the batch closes after a delay (10 minutes by default, a setting of the bot), or at once when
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

### The disturbance rule

The rule lives in the bot's role text (a new template, `roles/bot.md`, **P13, proposed**), not in
code, as the lead's orchestration rules do:

- **The bot answers alone** what a session asks that the user already decided (in the
  conversation, in the memory as the user's own words), what the code or the tracker answers,
  and how the work is done.
- **It raises to the user**, with its own `ask`, what changes what is built or how it is
  shipped, what spends something of the user's (money, another person's time, a release), what
  contradicts something the user said, and anything it is unsure is theirs.
- **The gate's requests are the user's and only shown**: the bot has no `approval_answer` for a
  led session's request (it has none today: "The pilot is told, it does not answer"), and its
  role text says to present them, with what it knows of them, never to argue for them.
- **It says what it did** without being asked, briefly, in the conversation: a card per session
  started, per result, per decision it took alone, so that the user can overturn it.

### The home page

The window opens on the bot's conversation (decision 3). It is the session page of the bot's
session, with:

- **Cards in the conversation** for its actions, each drawn from an event that exists: a session
  started (a launch of `agent_launch`, `launched_by` in `agent.show`), a result (a led session's report), "your call
  needed" (an `ask` of the bot's, the ask card; a request waiting for the user, its card with
  Allow and Deny), a routine's result (`routine.ran`). A click on a card's session opens that
  session's page.
- **The rail**: what the bot follows now (its subscriptions, `subscription.list`, each led
  session's line with its state), and "Waiting for you" (every request and question waiting for
  the user in the bot's tree and its led sessions). What the page shows besides those two is an
  open question for the maintainer. **(P14, proposed)**
- **The sidebar stays**, secondary: the bot's led sessions are under it, folded, as sessions an
  agent launched already are; the user's own sessions are where they are today.
- Every card that appears unfolds and fades in, every state that changes moves, as
  `docs/reference/gpui.md` says; the cards are built from the kit's components.

### The phone

The same conversation on the phone, from the first slice:

- **The bot's page is the app's first screen**, before Needs you, Sessions and Machines (a fourth
  destination of the bottom bar, the one it opens on). **(P15, proposed)**
- Its cards are the same view state, computed in Rust (`flottille-mobile`), drawn with Compose;
  answering a card is `answer` and `request` as on any session page.
- **Notices are unchanged**: an `ask` of the bot is a question to the user and is told to the
  phone as one (`crates/flottille/src/phone.rs`, kinds and ids only). The hub reads nothing more.

## The gate's part

Nothing is loosened:

- The bot is a root in its tree's mode, Ask, Auto or Full, the user's to set; its launches, its
  `session_send`, its `agent_stop` and its reads of another session are judged as any lead's.
- A launch in another project is held for the user every time; a first message or read across
  projects asks the leave once per pair; ending a session it does not lead is held every time.
- "No chain without the user" holds: a session the bot launched starts one only as base.
- The bot answers no request of the user's: no `approval_answer` for them, and none is added.
- A batch held is a delivery held: it carries no permission.

## Cost

- **What a wake costs**: a turn of the bot reads its whole context, cached while warm, and its
  tools list (10,000 to 14,000 tokens for a root at its start, `docs/research/tool-list-cost.md`).
  The cost is the number of wakes times the size of the context.
- **Batching divides the number of wakes**: ten led sessions each ending six turns an hour make
  sixty wakes an hour unbatched; with a 10-minute batch, at most six, plus the urgent ones. The
  delay is set against the provider's cache lifetime (`docs/agents.md`, "The prompt cache's
  lifetime"): under it, each digest finds the cache warm.
- **Compaction keeps the context small**: the bot's context is mostly digests and its own short
  answers; the threshold and "compact before the cache expires" (`docs/design.md` §5.8) apply.
- **A sorter (P12)** adds a small model's call per batch and saves strong turns; it is built only
  if the first slice shows enough empty digests.
- **Usage shows it**: the bot's session is a session of the Usage tab; the sorter, when built, is
  a part of its own beside the judge, the compactor and the memory writer.

## Machines are one

The bot adds no rule for another machine. It launches on another machine with `machine`, reads
and writes to a session there by its title, and is shown on every client as any session is; a
led session on another machine wakes it through the link as today. When the bot's machine is
off, the bot waits as any session of that machine does.

## One bot or several

**Proposed: one.** The maintainer sees no reason yet to talk to several, and a "dev" bot would
hold everything anyway.

- **What a second bot would add** (a docs helper, say): a context of its own that a long docs
  discussion does not fill, and a role text tuned for it.
- **What it would cost**: a second long-lived session woken and compacted on its own, a second
  place to look for what is going on, and the user choosing who to ask: the opposite of one
  interlocutor.
- **What gives the first without the second**: the one bot starts a led session with a brief for
  that work (a docs helper is a led session with that role text), which the user may also talk to
  directly. One way in, specialists behind it.

## Proposals for the maintainer

| | Proposal | Section |
|---|---|---|
| P1 | One bot per user: a root session flagged as the bot, not a new kind of agent | "Identity and long life" |
| P2 | Pinned: never ended by the inactivity sweep, ended only by the user with the one confirmation | "Identity and long life" |
| P3 | Its compaction is its own handoff by default | "Identity and long life" |
| P4 | First slice: the bot lives in `main` of a project the user picks | "Identity and long life" |
| P5 | Later: a place of its own, in no project | "Identity and long life" |
| P6 | It runs on one machine, chosen at its start; other clients show it as any session | "Identity and long life" |
| P7 | Launches in another project stay held every time, shown as a card in the conversation | "Reach across projects" |
| P8 | The note cap counts per day for the bot | "Memory" |
| P9 | The bot's digest is built again at each compaction | "Memory" |
| P10 | It recalls another project's memory through a session of that project | "Memory" |
| P11 | Plain turn ends and reports are held and given as one digest; urgent ones close the batch | "Batched wakes" |
| P12 | A small model sorts each batch, after the first slice and only if measured worth it | "Batched wakes" |
| P13 | The disturbance rule is the bot's role text, `roles/bot.md` | "The disturbance rule" |
| P14 | The home page's rail: what it follows and "Waiting for you" | "The home page" |
| P15 | The phone opens on the bot's page, a fourth destination | "The phone" |

## The first slice

A pinned bot session with its home page, its role's instructions and batched wakes, reusing the
rest. Each step is a ticket of its own, in this order, each with its tests on the fake agent:

1. **The bot's role** (P13): `roles/bot.md` and its entry in `ROLES`: the disturbance rule, how it
   pilots (led sessions, one task each, the brief), that it reads state rather than remembers,
   that it presents the gate's requests. A lead's tools, nothing more.
2. **The bot session** (P1, P2, P4, P6): start it (`agent.start` with the role, in the project the
   user picks), one per user, flagged; the sweep spares it; End asks with the confirmation that
   lists its led sessions; a `flottille bot` command, if one is wanted, comes with its place in
   the window, as every command does.
3. **Batched wakes** (P11): the batch for the bot's followings, its delay as a setting, what closes
   it, the digest delivery, kept across restarts.
4. **The home page**: the window opens on the bot's page when there is a bot; the cards of the
   conversation; the rail's two sections (P14); every motion of `docs/reference/gpui.md`.
5. **Cross-project cards** (P7): a held launch of the bot's is a card in its conversation, answered
   in place.
6. **The phone** (P15): the bot's page as the app's first destination, the same cards.
7. **The memory for a long life** (P8, P9): the note cap per day, the digest built again at each
   compaction.

What the slice measures, for the next decisions: how many digests end with no action (P12), how
often the bot asks the user, and what the bot costs a day in the Usage tab.

## Later

- External sources (tracker mentions, chat tools), all arriving at the bot, which dispatches
  (decision 6): a routine with an event already reaches a session; the bot would be that session.
- A place in no project (P5).
- The sorter (P12).
- 0.7's changes to the memory for the bot, from what the slice shows.

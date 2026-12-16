# Bots: interlocutors over the sessions

Research for #1895, milestone `v0.7 - Bot`. **No code in it.** It is the design to agree on
before any code: what the maintainer decided (2026-12-14 and after), what Flottille already has
that a bot is made of, what is new, and a first slice to build and try. Everything that is not
one of the maintainer's decisions is a **proposal**, numbered in "Proposals for the maintainer"
(P1 to P29, some since decided or removed, said there) so that an answer can name it, and marked
**(P<n>, proposed)** where the text says it. Nothing here is decided by this note.

## In short

- **A bot is the user's conversation over the sessions.** The user asks it; it starts sessions,
  talks to them, answers what it can, closes what is done, and brings the user only what must be
  theirs. The user can still open a session, and talk to any session, directly: a bot is the
  default way in, not the only one.
- **The user never has to read a session; the bot can do everything.** That is the principle
  every part of this design is checked against. The one exception is a gate request, which
  reaches the user as a notification they answer without opening the session.
- **A bot can do everything in its scope**, on every root session there, whoever opened it: read
  it, write to it, answer its questions, launch new sessions, close them. The scope is the user's
  leave. **Several bots may act on the same session.** Nothing is handed over or owned.
- **A bot hears about every root session of its scope**, every one, with nothing to follow or
  unfollow, and **no session ever knows about any bot**: the scope is a filter in the daemon over
  events it already sees. Each event is one line in the bot's inbox: *waits for you*, *asks you*,
  *needs your leave*, *failed*, *closed*. The user's message, *asks you* and *failed* wake it at
  once; *waits for you* and *closed* are gathered for a short window (2 min) and delivered
  together; *needs your leave* never wakes it. An optional cheap triage, visible on the bot's page,
  reads the *waits for you* lines and may keep them for later.
- **Several bots, each with its own role, scope and look**: a dev bot over the code projects, a
  docs bot over the site, a personal one. A "Bots" section heads the sidebar, above the projects,
  and the default bot opens at start: one place to look.
- **A bot is a session, not a second system.** It is a root session, pinned, with a role text of
  its own and the tools any session has, under the gate. Its role tells it to start a work session
  for anything long, to keep its own context, and to do small things itself.
- **Its memory is Flottille's own** (`docs/memory.md`), taken as 0.6 built it; a bot reads the
  real state (sessions, tickets, Progress) rather than remembering it. Where 0.6's memory does not
  fit a session that lives for months, this note says where, and proposes; 0.7 may change it.
- **The gate's requests stay the user's.** A bot presents them; it never answers them. That is the
  one rule common to every bot. Every call of a bot is judged in its tree's mode.
- **Cost, honestly**: a bot that must answer for every session reads every *waits for you*;
  gathering saves the re-reading of its context, not the reading. A guess for ten busy sessions:
  about 200 wakes a day with the 2-minute window, against 300 to 500 without.
- **First slice**: one bot, pinned, with its page, the default role, its scope, its inbox and when
  it wakes, in a project's main workspace, reusing the rest. Nothing in it
  limits the user to one bot. Nine steps, at the end.

## Decided (maintainer)

From #1895 (2026-12-14), the maintainer's answers to this note's versions and his reading of the
clickable prototype (2026-12-16):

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
10. **A bot can do everything in its scope, with no hand-over** (2026-12-16; it replaced "one pilot
    per session"). "I don't want to have to manage it. If we introduce bots, we introduce a guy who
    can do everything." On every root session of its scope, whoever opened it, a bot reads its
    conversation, writes to it, answers its questions when the gate allows, launches new sessions
    and closes them. **Several bots may act on the same session**: "locking ourselves into a
    notion of piloting is a bad idea for bots." There is no "Give to", no detach and no owner.
11. **No following** (2026-12-16; it replaced P5). "It follows no session, otherwise it will
    certainly miss some." A bot hears about every root session of its scope, all of them, with no
    follow, no unfollow and no marks on the sessions' rows. Two bots whose scopes overlap both hear
    about a shared session; overlapping scopes are the user's choice.
12. **The scope is the leave** (2026-12-16; P12 accepted). Inside its scope a bot asks no leave of
    its own: no leave per pair of sessions, and a launch or a close in another project of its scope
    is judged as any call rather than held every time. Every call is judged in the bot's tree's
    mode, and the gate's requests stay the user's.
13. **The sessions a bot launches are the user's** (2026-12-16; P24 accepted), and **"the system
    must let me never read them, and the bot must be able to do everything."** Wherever the user
    would otherwise have to read a session to unblock something, the bot can do it instead. The one
    exception is a gate request, which reaches the user as a notification, answered without
    opening the session.
14. **The bot has the tools a session has** (2026-12-16; it replaced P20): `fs_read`, `fs_write`,
    `fs_edit`, `run` and the rest, under the gate as usual. Its role tells it to launch a work
    session for anything long (code, a ticket, a review), to keep its own context; it may do small
    things itself (read a file, run a check, fix a line).
15. **Its memory is Flottille's own.** The product lives without any outside memory tool. 0.6's
    memory (#677, #938) is the app's base memory, not built for the bot nor aimed at it
    (`docs/memory.md`, decision 4); 0.7 may take it as it is, improve it or change it. A bot keeps
    what lasts (the user's preferences, decisions taken) outside its conversation, compacts
    regularly, and reads the real state from Flottille rather than remembering it.
16. **A rendering of its own**: the user's conversation with it, its actions as cards (a session
    started, a result, "your call needed"); the projects' sessions stay in the sidebar as the place
    to dig in.
17. **A rule for disturbing the user**: a bot answers alone what it can and raises only what must
    be the user's. The gate's requests stay the user's: a bot presents them, never approves in
    their place.
18. **Cost**: wakes are batched rather than a turn per session's turn, possibly a cheaper model to
    sort and the strong one to decide.
19. **Inputs**: the phone from the start (it is the same conversation, on the phone); external
    sources (tracker mentions, chat tools) later, all arriving at a bot, which dispatches.
20. **Both ways in**: the user keeps opening sessions directly; a bot is the default way in. A
    transition, not a switch.
21. **A session never knows about any bot** (2026-12-16). Nothing is coupled: the bot's scope is a
    filter in the daemon over the events it already sees for every root session. A bot made at any
    time receives events from then on, and at its first wake the list of its scope's current root
    sessions with their states; deleting a bot stops its events. No session names a bot, and no
    rule wakes a bot because a session named it.
22. **The events and when the bot wakes** (2026-12-16). For each root session of its scope, the
    daemon puts one line in the bot's inbox: the project, the session's title and the event, one of
    *waits for you* (the turn ended and it waits for a message; the last lines of its message),
    *asks you* (a question card; the questions), *needs your leave* (a gate request; information
    only, the decision stays the user's), *failed* (an error, the agent down, a quota) and *closed*.
    The user's own message to the bot is an event too. The user's message, *asks you* and *failed*
    wake it at once; *waits for you* and *closed* are gathered during a short window, then delivered
    together; while the bot works, every line waits and comes in one wake at its turn's end; one
    wake covers everything waiting; *needs your leave* never wakes it.
23. **The triage is visible** (2026-12-16). It applies to the *waits for you* lines: is there
    something for the bot to answer or decide, or only progress to keep for the next digest? The
    bot's page has an Activity list with each verdict (woke, kept, dropped) and a one-line reason;
    when the triage wakes the bot, a quiet line in its conversation says `Woken by the triage:
    <event>`.

## What exists and is reused

Every line here is built and documented, as it is today. "What is new" says what a bot changes.

| A bot needs | What Flottille has today | Where |
|---|---|---|
| To start a session for a piece of work | `agent_launch {kind: "led" \| "handed", title, brief, workspace? \| new_workspace?, project?, machine?, model?, effort?}`: a real root session of the project, in its own workspace or `main`, judged as a write | `docs/tools.md`, "Sessions an agent starts"; `crates/flottille/src/launches.rs` |
| A short helper in its own place | `agent_launch {kind: "child", …}`: a part of its task, in its place, that reports to it | `docs/tools.md`, "The tree's tools" |
| To hear a session | A subscription of the source `session`: a `session-turn-ended` delivery at each end of its turn, with why (asked, reported, failed, ended), its last message cut at 2,000 characters, its open questions and the requests waiting for the user | `docs/tools.md`, "Following a session"; `crates/flottille/src/subscriptions.rs` (`TURN_ENDED`) |
| To talk to a session | `session_send`, judged as a write; to a session it did not start, the user's leave once per pair | `docs/tools.md`, "Sessions that talk to each other" |
| To read a session | `session_read`, a page at a time, framed as data, its open questions first; a child is refused (read through its parent) | `docs/tools.md`, "Sessions that read each other"; `crates/flottille/src/session_read.rs` |
| To close a session | `agent_stop` on a session it leads (judged); any other is held for the user every time | `docs/tools.md`, "Ending another session" |
| To answer a session's question | A led session's `ask` goes to its pilot, who answers with `session_send`; a message the user writes answers every ask open | `docs/tools.md`, "Where a question goes", "Answering an ask" |
| To do small things itself | A root's tools: `fs_read`, `fs_list`, `search`, `fs_write`, `fs_edit`, `run`, `workspace`, `tickets`, `forge`, `web`, under the gate | `docs/tools.md`; `docs/design.md` §4.3 |
| A gate request answered without opening the session | The request's card holds the whole call (the session page's "Waiting for you", the inbox, the bell); the phone's notification has Allow and Deny | `docs/design.md` §10; `docs/remote.md`, "Notifications" |
| To ask the user | A root's `ask` goes to the user: the ask card, the inbox, `agent.answer` | `docs/tools.md`, "Answering an ask" |
| To wait on the outside | `forge subscribe`, `tickets subscribe`, `wake`, automatic subscriptions | `docs/design.md` §5.6 |
| Work that starts by itself | Routines, with `routine` for an agent and their result rung to the user | `docs/design.md` §5.10, `docs/tools.md` "Routines" |
| Not to be woken in loops | A following pauses after fifty messages between the two agents without the user | `docs/tools.md`, "No endless back and forth" |
| Knowing when work is integrated | `led-integrated`: a session reported and its branch is in the base | `docs/tools.md`, "Following a session" |
| A long life | Compaction by the compactor or the agent's own handoff (`summary` of `compaction.toml`), same agent id, `<flottille_state>` with its children, subscriptions and runs; compaction before the cache expires | `docs/design.md` §5.8; `crates/flottille/src/compaction.rs` |
| Surviving restarts and deaths | A restart resumes every session as it was; a death loads the same session; nothing delivered twice; an ended root is resumed with `agent.resume` (the user's) | `docs/design.md` §5.5; `docs/agents.md` |
| A spent quota | The session waits for its reset and may resume at it | `docs/design.md` §5.9 |
| A small model run by Flottille | The judge, the compactor, the memory writer: one process, no tool, their model chosen in Settings | `docs/design.md` §5.8, §7.1; `docs/memory.md` |
| Memory | `memory {note, recall, show, types}`, the start digest, the global entries in the hub | `docs/memory.md`; `crates/flottille/src/memory*.rs`, `memory_tool.rs` |
| Other projects | `agent_launch` and `session_send`/`session_read` with `project`, held for the user | `docs/tools.md`, "In another project" |
| Other machines | `agent_launch` with `machine`; every tree tool reaches a session of another machine as one of this machine | `docs/tools.md`, "The tree's tools"; `docs/remote.md`, "Machines are one" |
| The tickets and their state | `tickets` (with `progress`), `forge`, the project's Progress page | `docs/tickets.md`, "Progress" |
| What waits for the user | The notification centre (`notifications.list`), the inbox (`inbox.list`), the session page's "Waiting for you" | `docs/design.md` §10 |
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
- **its scope** and **its look**: where it acts and hears, and how it is drawn ("Scope", "Its
  look");
- **its inbox**: every root session of its scope reports to it through the daemon, one line per
  event, and a few kinds wake it ("What a bot hears, from whom, how");
- **its page**: its row in the sidebar's Bots section, its rail ("The bot's page");
- **the memory points** of a session that lives for months ("Memory").

Its tools are a session's (decision 14), with the gate as usual. Everything else is any root's: it
is started, resumed, stopped, judged and compacted as one.

**It works on root sessions only** (decision 8). Its tools already say so: `session_read`,
`session_send` and `agent_stop` refuse a child of another session, and the `agent_*` tools reach
only its own children. A root's children are seen through that root (its reports, its
`session_read`), never written to by the bot.

### What a bot may do

**The principle (decision 13): the user never has to read a session, and the bot can do
everything.** The one exception is a gate request: it is the user's, and it reaches them as a
notification they answer without opening the session.

Inside its scope, on every root session, whoever opened it (decisions 10, 12):

| A bot | With | What changes from a lead today |
|---|---|---|
| reads its conversation | `session_read` | no leave per pair asked of the user |
| writes to it | `session_send` | no leave per pair asked of the user; judged as a write, as ever |
| answers its questions | `session_send`, which closes the open `ask` it answers | the bot may answer a question asked of the user (P23) |
| launches new sessions | `agent_launch` with `kind: handed` | the session is the user's (decision 13); in another project of its scope, judged rather than held every time |
| closes them | `agent_stop` | a session it did not launch, judged rather than held every time |
| does small things itself | a session's tools | read a file, run a check, fix a line, in its home place |

**Every step checked against the principle.** Each case where the user would otherwise have to
open a session to unblock it:

| A session… | Today the user | With a bot |
|---|---|---|
| asks the user a question (`ask`) | opens the card or the session, answers | the bot answers it (P23); what is the user's it asks in its own conversation, the question restated whole, and relays the answer |
| holds a call for approval, asks a vault entry, a connection's write (*needs your leave*) | answers the card | **the user still answers**: the card holds the whole call and comes as a notification, Allow and Deny on it, on the phone too; nothing to read in the session. The bot says it in its conversation, with what it knows of it |
| reports | reads the report, decides what next | the bot reads it, checks the work (its tools, `forge`), merges or asks for changes, closes the session |
| ends a turn and waits for a message (*waits for you*) | notices, reads, writes to it | the bot gets the line with its last words, reads more if needed, writes to it |
| fails, or ends | reads why, resumes or starts again | the bot reads why and resumes it (P27) or starts a new session |
| is integrated (`led-integrated`) | closes it, removes its workspace | the bot closes it and removes its workspace, in any project of its scope (P25) |
| talks with the bot fifty times without the user (the pause today's followings have, kept for a bot and a session, P26) | reads the exchange, writes or Resumes | a card in the bot's "Waiting for you" says the bot and the session are paused, with their last line each and Resume (P26); nothing else to read |
| waits for its quota's reset | nothing | nothing: the bot hears it and the wait, and goes on with others |
| asks to start a session of its own (a chain step, base) | answers the card | a gate request: the user answers the card, as above |

**Sessions a bot launches are the user's** (decision 13). A bot launches with `kind: handed`: the
session is a root of its project, the user's to talk to, with no pilot. Its questions go to the
user, and every bot whose scope holds it hears them and may answer (P23). Nothing ends with a bot
but its own helpers: a session it launched lives on when the bot stops. "No chain without the user"
holds as for any session an agent launched: such a session starts one of its own only as base.

**A bot answers a session's question** (P23, proposed). A session's `ask` to the user is an *asks you*
line, which wakes the bot at once ("What a bot hears, from whom, how"); a bot may answer it with `session_send`, judged as any
write, and that message closes the question as the user's message would: the card folds, saying
`answered by Dev`, and the user may still write their own word after it. A question the bot does
not answer stays the user's, and the bot restates it in its own conversation so that the user
answers there. **A gate request is never a bot's to answer.**

**Its project tools reach its scope** (P25, proposed). The bot's `workspace`, `tickets` and `forge`
act on its home project today. To close what is done anywhere in its scope without the user (a
workspace to remove, a ticket to close, a pull request to merge in another project), they take a
`project` of its scope, judged as in that project. The alternative, asking a session of that
project to do it, works with nothing new but costs a session each time.

**It resumes a session of its scope** (P27, proposed): an action of `agent_stop`'s family that does
what `agent.resume` does for the user, judged as a write, so that a failed session never waits for
the user to read why.

### Two bots on one session

**Proposed (P6): no locking.** Two bots whose scopes overlap both hear about a shared session
(decision 11), and both may write to it; their messages are queued as any message is
(`docs/design.md` §5.2), each delivered between the session's turns, under a line that names its
sender (`Dev wrote to this session:`). The session's agent reads both and answers each in turn.
**Each bot sees the other's messages**: the *waits for you* line of the turn that followed says
so (`after a message of Docs`), and `session_read` which gives the messages of other agents
framed as theirs (today it leaves them out). A bot that sees another at work on a session may leave
it or write to the other bot; its role text says which. Nothing stops two bots from disagreeing;
the user sees both in the session if they ever open it.

### The user talks to any session

**Proposed (P7)**: the user may always talk to any session directly, as today. The *waits for you*
line of the turn that followed says so (`after your message: "use the new token format…"`,
shortened), so that no bot is surprised or steps into the user's talk. It is no event of its own.

### What a bot hears, from whom, how

**Nothing is coupled** (decision 21). No session is told of a bot, no tool of a session names one,
and nothing a session writes is read to find one. The daemon already sees, for every root session,
the events it says today (`docs/events.md`): `agent.turn_ended`, `agent.asked`,
`approval.requested`, `agent.failed`, `agent.quota`, `agent.ended`. **A bot's scope is a filter
over them**: for each such event of a root session of a project in its scope, the daemon puts one
line in that bot's inbox, kept in the store, so a restart loses none.

- **From whom**: every root session of the scope, whoever opened it, the user or a bot. Not their
  children (decision 8), and not a bot's session, its own included: bots talk to each other with
  `session_send` (P28, proposed).
- **From when**: a bot made at any time receives events from then on; its first wake carries the
  list of its scope's current root sessions with their states (`agent.list` filtered by its
  scope), so it starts knowing where everything stands. A project added to the scope is listed the
  same way at the next wake.
- **Until when**: deleting a bot stops its events; a project taken out of its scope stops that
  project's. A stopped bot keeps receiving: its inbox is read when it is resumed.

**The lines** (decision 22), each `<project> · <session title> · <event>`:

| Event | When | The line carries | Wakes the bot |
|---|---|---|---|
| *waits for you* | the turn ended and the session waits for a message (`agent.turn_ended`, nothing running) | the last lines of its message (500 characters, the rest a `session_read` away), and that the turn followed the user's own message or another bot's when it did (P6, P7) | gathered (window) |
| *asks you* | a question card (`agent.asked`) | the questions, each with its options | at once |
| *needs your leave* | a gate request (`approval.requested`): a call held, a vault entry, a connection's write | the call in one line; **information only**, the decision is the user's | never |
| *failed* | an error, the agent down, a quota (`agent.failed`, `agent.quota`) | why, and the reset for a quota | at once |
| *closed* | the session ended (`agent.ended`) | why, and who closed it | gathered (window) |
| the user's message | the user writes to the bot | the message | at once |

**When the bot wakes** (decision 22):

- **at once** for the user's message, *asks you* and *failed*;
- **after a short window** for *waits for you* and *closed*: the first such line opens the window,
  and when it closes every line gathered is delivered together. **2 minutes, proposed (P16)**: a
  setting of each bot, `Updates from its sessions: gathered for 2 min (your messages, questions
  for you and failures come at once)`;
- **while the bot is working**, every line waits, and all come in one wake at the end of its turn;
- **one wake covers everything waiting**: a wake at once for *asks you* carries the lines gathered
  so far with it, and closes the window; there is never a wake per line;
- ***needs your leave* never wakes it**: the line is in the inbox for the bot to see at its next
  wake, and the request reaches the user as a notification, answered without opening the session
  (decision 13).

**What a wake gives**: one delivery, its lines in order, several *waits for you* of one session
since the last wake folded into one (the latest message, and how many turns). It is framed as data,
masked, its session texts escaped, as `session-turn-ended` is today.

**The triage** (decision 23; P17, proposed: its model and default). Off by default; a switch on the
bot's page, **"Sorted by a small model"**, with its model (Haiku, say; chosen per bot, as the
judge's is). It applies to the *waits for you* lines only, each as it comes: a small model reads
that line and the bot's role text, and answers one word, with a one-line reason:

- **wake**: there is something for the bot to answer or decide; the bot is woken now, with
  everything waiting, and a quiet line in its conversation says `Woken by the triage: app · Login ·
  waits for you`;
- **keep**: only progress; it stays for the next wake;
- **drop**: nothing for the bot; it leaves the inbox (it stays in the session).

Example: a session ends a turn writing "I'm stuck, I need a decision on the token format", asking
nothing with `ask`: the triage says **wake**, "it asks for a decision in its text". A session that
writes "tests pass, moving on to the docs" is **keep**. With the triage on, *waits for you* lines
the triage keeps wait for the next wake instead of closing a window: only its **wake** and the
lines that wake at once wake the bot.

**The Activity list** on the bot's page shows each verdict, newest first: the line, woke, kept or
dropped, and the reason. The user sees what the triage decided and corrects the role text when it
is wrong. It is run as the judge and the compactor are: one process, no tool, the line given as
data; it never answers anything, for the user or the session. Its calls are a part of the Usage
tab.

**Rejected: a periodic timer** ("every N minutes", P18): it woke the bot while nothing happened.
The 2-minute window is not one: it opens only when a line comes.

### Work sessions and helpers

Guidance in the bot's role text (decision 14), not a missing tool. **(P19, proposed)**

- **A work session** for anything long: code, a ticket, a review. A root session of the project
  (`agent_launch` with `kind: handed`), in a workspace of its own, on a strong model; the bot keeps
  its own context for talking with the user and the sessions. The user may open it and talk to it,
  as to any session.
- **A helper** for a short task: a lookup, a summary, reading many files. A child of the bot's own
  (`agent_launch` with `kind: child`), on a cheap model, in the bot's place, reporting to the bot;
  it is not in the sidebar, only in the bot's rail while it runs.
- **The bot itself** for small things: read a file, run a check, fix a line, with its own tools,
  in its home place (the project's main checkout), under the gate.
- **The model and effort per launch**: a default per kind in the bot's settings (work sessions:
  the strong model the user picks, a high effort; helpers: a small model, a low effort), passed as
  `model` and `effort` of `agent_launch`, which takes them today; the role text may refine it (a
  review on the strongest model, a quick lookup on the smallest). An explicit choice of the user's
  in the conversation wins.
- **The user stays in charge of the shape**: "start a session for X" in the conversation is a work
  session, whatever the bot would have chosen; and a session the user starts themselves is in the
  bot's scope like any other.

### Pinned

**Pinned is something any root session can be** (decision 3). Today the inactivity sweep (off by
default, `docs/design.md` §5.7) ends a root at rest after the days the user set: a bot at rest
would be ended.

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
  lives on, the user's, still heard by any other bot whose scope holds it. A stopped bot is resumed
  as any ended root (`agent.resume`); what came meanwhile is in its first wake.
- **when its machine is off**: it is off with it, as any session of that machine, and what is
  gathered for it waits there; it resumes when the machine is back (`docs/design.md` §5.5).
- **when its agent process fails**: it is restarted as a session is resumed after a death (the same
  session loaded, its last turn said cut); a bot that fails again past the replacement limit is
  shown failed, as a root is, with a notification, and the user resumes it.

A spent quota is no stop: the bot waits for the reset as any session (`docs/design.md` §5.9), and
resumes there when "Resume sessions when the quota resets" is on.

### Scope

**A bot's scope is a list of projects, or all** (decision 6), where it acts (decision 10), hears
(decision 11) and needs no leave of its own (decision 12).

- **Outside it, refused first.** A call of the bot's that names a session or a project outside its
  scope (`agent_launch` with `project`, `session_read`, `session_send`, `agent_stop`, a `project`
  of its tools) is refused before anything is asked, naming the scope (`refused: kit is not in this
  bot's scope (app, site): the user changes it on the bot's page`). **(P3, proposed)**
- **Inside it, judged as any call** in the bot's tree's mode, with no leave of its own.
- **"All"** follows the projects as they are registered: a project added later is in it.
- **The scope and the home place.** The bot lives in one project's main workspace, its home
  place, and the home project is always in its scope. The home place is where its own files and
  commands are (`fs_*`, `run`, its helpers' place) and its memory's project; the scope is which
  projects' sessions it hears and reaches, and, with P25, where its `workspace`, `tickets` and
  `forge` act. A bot whose scope is "all" still has one home.
- The user edits the scope on the bot's page (its Role section) and when they start the bot. A
  project taken out of the scope stops its events reaching the bot; the sessions stay as they are.
  Overlapping scopes are the user's choice (decision 11).

### Its look

**The user's** (decision 7): a colour, an icon of the kit's set, or a picture of their own (PNG),
chosen when the bot starts and changed on its page. It is the bot's mark on its row, on its cards
and on the phone; the session's title is its name. **(P4, proposed: the picture)** A picture is
kept by Flottille as the user's own data, read once and stored small (a square of 128 px), never
sent to an agent, and travels to the user's other machines and the phone as the bot's other
settings do.

### Long life

- **Compaction is the same as any session's** (`docs/design.md` §5.8): the same agent id, its
  role text given again, and `<flottille_state>` already carries its children, subscriptions and
  runs. The only choice is who writes the summary, an option that exists already (`summary` of
  `compaction.toml`: the compactor or the session's own agent). It is global today; proposed: a
  bot's summary is written by its own agent, which knows what it is in the middle of, so the option
  becomes settable per session too. **(P8, proposed)**
- **Restarts and deaths**: nothing new (`docs/design.md` §5.5); "How a bot stops" above.
- **Its home place**: a session lives in a project today (`agent.start` takes `project`). Two ways:
  - **The project's main workspace**: the project's own main checkout, as a session started in
    the project folder is, with no new worktree made. The user picks the project when they start
    the bot, among its scope. Nothing new to build. **(P9, proposed for the first slice)**
  - **A place of its own, in no project**: no folder, every project of its scope reached alike.
    Cleaner for an interlocutor that delegates, but a session with no project is new in every
    layer (the store, the gate's place, the memory's scope, the tools' lists). **(P10, proposed for
    later, once the first slice has been used)**
- **Its machine**: the one it runs on, chosen when it starts (this one by default). Every other
  client, the window of another machine and the phone, shows it as any session of another machine
  is shown (its ghost, `docs/remote.md`). No rule of its own. **(P11, proposed)**

### Memory

A bot uses 0.6's memory as it is: `memory note` for what lasts (a decision with its reason, a
preference the user stated), `recall` when it needs it, the digest at its start, the global
entries in the hub so that what is about the user follows them. What happens in its scope is not
memory: it is Flottille's state, read at each wake. Three points where a session that lives for
months does not fit 0.6:

- **The note cap**: today an agent may file at most 20 memory notes per session (`docs/memory.md`
  D4), and a session that lives for months reaches that in days. Proposed: for a pinned session,
  the cap counts per day. **(P13, proposed)**
- **The digest is built once, when the first message is sent**, and that first message is given
  again after a compaction (`docs/memory.md`, "The digest"): a bot started in March would still be
  given March's digest in June. Proposed: for a pinned session, the digest is built again at each
  compaction. **(P14, proposed)**
- **A session reads its own project's entries and the global ones, never another project's**
  (`docs/memory.md`, "When it is read"). A bot covers several projects. Proposed: it recalls in
  another project of its scope through a session of that project (it asks it); a `recall` with
  `project` within the scope is the alternative, and a change to decision 2 of the memory. **(P15,
  proposed: through a session first)**

### The bot role

Each bot's role text holds its own disturbance rule (decision 4). **Common to every bot, and fixed
by Flottille rather than by any role text, is only this: the gate's requests stay the user's.** A
bot has no `approval_answer` for a request of a session of its scope, and no text it is given can
change that.

`roles/bot.md` is the **default** a new bot starts from: the user starts a bot, its role text is
a copy of the default, and the user edits it for that bot (a docs bot says what it may decide
alone about wording, a personal bot about the user's calendar). **(P21, proposed)**: the text is
kept with the bot, edited from its page (the rail's Role section) or the command line; since an
agent's instructions are built once and cached, an edit applies from the bot's next new session
(its next compaction, or at once by a compaction the user asks), and the page says so. The triage
reads the same role text.

The default rule it starts from:

- **The user never has to read a session**: the bot reads, decides what it can, and brings the
  user only what is theirs, restated whole in its own conversation.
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
- **It keeps its context for talking**: a work session for anything long, a helper for a short
  task, small things itself ("Work sessions and helpers"), the model and effort from its settings.
- **It leaves a session another bot is working in** unless it has something of its own to say
  there.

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
  `agent_launch`, `launched_by` in `agent.show`), a session closed, a result (a report it read),
  a question it answered, `Woken by the triage: <event>` as a quiet line, "your call needed" (an `ask` of the bot's, the ask card; a request
  waiting for the user, its card with Allow and Deny), a routine's result (`routine.ran`). A click
  on a card's session opens that session's page.
- **The rail, three sections**:
  - **Waiting for you**: every request and question waiting for the user in the bot's scope and its
    own tree, each answered in place; a pause of the bot with a session (P26);
  - **Following** (the name the prototype gave it): with no following (decision 11), it lists the
    sessions of its scope that are active, each with its project and state, the lines waiting in its inbox, its helpers while they run, folded, and its other subscriptions (`subscription.list`)
    with Cancel. Its name is the maintainer's to keep or change ("Its sessions", say);
  - **Role**: its role text, its scope, its look, "Updates from its sessions" (and the triage's
    switch and model), the models of its work sessions and helpers, "Stays open", with Edit.
- **Activity**: the triage's verdicts, each line with woke, kept or dropped and its reason (decision
  23). Proposed as a fourth section of the rail, folded at first, shown only while the triage is
  on (P29, proposed: its place).
- **The projects stay below**, their sessions as today; nothing marks which bot hears them, since
  every bot of the scope does.
- Every row, card or section that appears unfolds and fades in, every state that changes moves,
  switching bots cross-fades, as `docs/reference/gpui.md` says; built from the kit's components.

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
  header opens.
- Its cards are the same view state, computed in Rust (`flottille-mobile`), drawn with Compose;
  answering a card is `answer` and `request` as on any session page.
- **Gate requests reach the phone as they do today**: a notification with Allow and Deny, the
  whole call on it, answered with the screen off; the user never opens the session for it
  (decision 13). An `ask` of a bot is a question to the user and is told the same way
  (`crates/flottille/src/phone.rs`, kinds and ids only). The hub reads nothing more.

## The gate's part

What stays, and what the scope changes:

- **Every call of a bot is judged** in its tree's mode, Ask, Auto or Full, the user's to set: its
  launches, its `session_send`, its `agent_stop`, its reads of another session, its own files and
  commands (decision 14), as any root's.
- **What the scope changes** (decision 12): inside it, the leave per pair of sessions is not
  asked, and a launch or a close in another project, or a close of a session it did not launch, is
  judged rather than held every time. The user's leave is the scope they gave the bot. Outside the
  scope, a refusal before anything is asked (P3).
- **The gate's requests stay the user's**: a bot answers none, has no `approval_answer` for them,
  and none is added, whatever its role text says. They reach the user as notifications with the
  whole call, answered without opening the session (decision 13). A bot answers a session's
  *question* (P23), never a *request*.
- "No chain without the user" holds for what a bot launched: such a session starts one of its own
  only as base.
- An event gathered is a delivery held: it carries no permission; the triage reads data and
  answers nothing. A pin is no permission either.

## Cost

**Under "the user never reads a session", the bot reads every *waits for you*.** A session that
waits for a message needs someone to answer it, and that someone is the bot. Gathering does not
save that reading: the lines are read all the same. **What gathering saves is the re-reading of
the bot's own context**, paid at every wake. The earlier estimate of about 50 wakes a day assumed a
bot that ignores most turn ends; under the principle it cannot, and that figure is withdrawn.

**An estimate, with its guesses said.** Ten busy root sessions in the scope, each ending a turn
about every 10 minutes for 8 hours: **about 480 *waits for you* a day** (a guess at a busy day;
measured nowhere yet), with about 10 *asks you*, 5 *failed*, 5 *closed* and 20 messages of the
user. The bot's context at a wake: about 40,000 tokens (a guess: its tools list, 10,000 to 14,000
at its start, `docs/research/tool-list-cost.md`, and its compacted conversation), mostly read from
the prompt cache, which a bot woken every few minutes keeps warm. Each line about 200 tokens (500
characters of message and its header).

| Mode | Strong wakes a day | Context re-read a day | Lines read a day | Small-model calls |
|---|---|---|---|---|
| No window: each line wakes it, lines coalescing only while it works | about 300 to 500 (a guess: it depends on how long its turns are) | about 12 to 20 million tokens, mostly cached | about 100,000 tokens | none |
| **The 2-minute window (the default)** | **about 200** (a guess: about one window every 2 to 3 minutes of a busy day, plus the 35 at-once wakes, which also take what waits) | **about 8 million tokens, mostly cached** | about 100,000 tokens | none |
| The window and the triage | about 60 to 120 (a guess: the at-once wakes, plus the triage's "wake" on 10 to 20 % of the lines) | about 2.5 to 5 million tokens | about 100,000 tokens, read when the bot next wakes | about 480 calls, about 2,000 tokens each (about 1 million small-model tokens) |

- **The lines are the floor.** About 100,000 tokens a day of *waits for you* are read whatever the
  mode; what changes is how often the bot's 40,000-token context is read again around them, and
  what the bot then does (a `session_read`, an answer, a launch), which no mode changes and this
  estimate does not count.
- **The window halves the wakes** of a busy day; the triage halves them again, at the price of a
  small model's call per line. Which is cheaper depends on the provider's prices and on how often
  the triage says **wake**: the first slice measures both before the triage's default is chosen.
- **A quiet scope is cheap**: few sessions, few lines, few wakes; a bot at rest costs nothing, no
  timer waking it.
- **Overlapping scopes**: each bot gets the lines of every session of its scope (decision 11). Two
  bots whose scopes both hold the same ten busy sessions pay each its own wakes: about twice the
  figures above together. That is the price of overlapping scopes, which the user chooses.
- **The cache**: on a busy day the bot's cache stays warm between wakes; on a quiet one it expires,
  and "compact a session resumed after its cache expired" (`docs/design.md` §5.8, 6) keeps that
  wake small.
- **Compaction**: 480 lines a day fill the bot's context; it compacts as any session does, more
  often than a lead, and long work goes to work sessions (P19), which keeps its own turns short.
- **Usage shows it**: each bot's session is a session of the Usage tab; the triage is a part of
  its own beside the judge, the compactor and the memory writer.

## Machines are one

A bot adds no rule for another machine. Its scope's sessions on another machine report to it
through the link as a session of this machine does; it launches there with `machine`, reads,
writes to and closes a session there by its title, and is shown on every client as any session
is. When a bot's machine is off, the bot waits as any session of that machine does, its events
gathered. Two bots on two machines are two sessions, and may act on the same session as two bots
on one machine.

## Several bots

**Several, each a root session with its own role text, scope and look** (decisions 2, 6, 7). The
case for it:

- **A dev bot** looks after the work on the code projects: tickets, sessions in workspaces, pull
  requests, its rule tuned to what may be merged without the user.
- **A docs bot** keeps the documentation and the site: a long discussion of wording does not fill
  the dev bot's context, and its rule says what it may decide alone about words.
- **A personal bot** for what is not a project's work: the user's notes, their routines, their
  machines; it would be the first to want a place in no project (P10).

**What each costs**: a session woken by its inbox (above), its own context and compactions, its
own memory notes. Nothing is shared but the memory's global entries, which every bot reads as any
session does. A bot whose scope is quiet costs nothing but its row.

**Scopes may overlap** (decision 11): the dev bot and the docs bot both hear the site's code; each
acts as its role says, their messages queue in a session they share, and each sees the other's in
its lines (P6).

**One place to look all the same**: the sidebar's Bots section lists every bot with what each
waits for the user on, and the window opens on the default one; "Needs you" on the phone and the
notification centre hold every request and question in one list, as they hold every session's
today. The user talks to the bot of the subject, or to the default one, which may pass a subject to
another bot by writing to it with `session_send`.

## Proposals for the maintainer

| | Proposal | Status | Section |
|---|---|---|---|
| P1 | A bot is a pinned root whose role is `bot`, with a scope and a look: no new kind, no count check | proposed | "What a bot is" |
| P2 | Any root can be pinned (`agent.pin`), shown as "Stays open: never closed for inactivity" | proposed | "Pinned" |
| P3 | Outside its scope a bot's call is refused before it is asked | proposed | "Scope" |
| P4 | A picture as a bot's look is kept small by Flottille, never sent to an agent | proposed | "Its look" |
| P5 | Following as the bot's own act, marks on the rows | removed: decision 11, no following | |
| P6 | Two bots on one session: no locking; messages queued; each sees the other's in its lines and in `session_read` | proposed | "Two bots on one session" |
| P7 | The *waits for you* line says when the turn followed the user's own message | proposed | "The user talks to any session" |
| P8 | A bot's summary is written by its own agent: the existing `summary` option, settable per session | proposed | "Long life" |
| P9 | First slice: a bot's home is the main workspace (main checkout, no new worktree) of a project of its scope | proposed | "Long life" |
| P10 | Later: a place of its own, in no project | proposed | "Long life" |
| P11 | A bot runs on one machine, chosen at its start; other clients show it as any session | proposed | "Long life" |
| P12 | The scope is the user's leave | decided: decision 12 | "What a bot may do" |
| P13 | The note cap counts per day for a pinned session | proposed | "Memory" |
| P14 | A pinned session's digest is built again at each compaction | proposed | "Memory" |
| P15 | A bot recalls another project's memory through a session of that project | proposed | "Memory" |
| P16 | *waits for you* and *closed* gathered for a window of 2 minutes, a setting of each bot | proposed | "What a bot hears, from whom, how" |
| P17 | The triage's model (a small one, chosen per bot) and its default: off | proposed | "What a bot hears, from whom, how" |
| P18 | A periodic timed wake | removed: rejected, it woke the bot while nothing happened | "What a bot hears, from whom, how" |
| P19 | Guidance: a work session for anything long, a helper for a short task, small things itself | proposed | "Work sessions and helpers" |
| P20 | A bot has no file write and no `run` | removed: decision 14, a session's tools | |
| P21 | A bot's role text is a copy of `roles/bot.md`, kept and edited per bot, applied from its next new session | proposed | "The bot role" |
| P22 | On the phone, Sessions starts with the Bots section and the app opens on the default bot | proposed | "The phone" |
| P23 | A bot may answer a session's question to the user with `session_send`, which closes it; never a gate request | proposed | "What a bot may do" |
| P24 | A bot launches sessions as the user's | decided: decision 13 | "What a bot may do" |
| P25 | A bot's `workspace`, `tickets` and `forge` take a `project` of its scope | proposed | "What a bot may do" |
| P26 | The fifty-message pause, today a following's, applies to a bot and a session that talk without the user; it is a card in the bot's "Waiting for you", with Resume | proposed | "What a bot may do" |
| P27 | A bot resumes a failed or ended session of its scope, judged as a write | proposed | "What a bot may do" |
| P28 | A bot hears no bot's session, its own included: bots talk with `session_send` | proposed | "What a bot hears, from whom, how" |
| P29 | The triage's Activity list is a fourth section of the rail, folded, shown while the triage is on | proposed | "The bot's page" |

## The first slice

One bot, pinned, with its page, the default role, its scope and hearing it, reusing the rest. The
model allows several bots, and several bots on one session, from the start: nothing in the code
checks for one bot. Each step is a ticket of its own, in this order, each with its tests on the
fake agent:

1. **Pinned sessions** (P2): the pin on any root, its daemon method, a pinned session never ended
   for inactivity, "Stays open: never closed for inactivity" in the session's menus and rail, the
   pin on the sidebar's row, the phone and command line places.
2. **The bot role** (P19, P21): `roles/bot.md` and its entry in `ROLES`, the principle that the
   user never reads a session, the default disturbance rule, when to start a work session, a
   helper or do it itself, that it works on roots only, reads state rather than remembers, and
   presents the gate's requests; the role text kept with the bot and editable, applied from its
   next new session.
3. **Starting a bot** (P1, P4, P9, P11): `agent.start` with the role `bot` and a session's tools, in
   the main workspace of the project the user picks, pinned from the start, its look and its
   default mark; stopping, deleting and resuming it ("How a bot stops"). A `flottille bot`
   command, if one is wanted, comes with its place in the window, as every command does.
4. **The scope** (P3, decisions 12 and 13): the list of projects or all, kept with the bot;
   refused outside it before the gate; inside it, the leave per pair not asked, launches and closes
   judged; sessions launched as the user's.
5. **The bot's inbox** (decisions 21, 22; P16, P6, P7, P28): the scope as a filter in the daemon
   over the events it already sees; the five kinds of line and the user's message; the list of the
   scope's sessions at the first wake; at once, the 2-minute window, what waits while the bot
   works, one wake for all; *needs your leave* never waking it; `session_read` showing other
   agents' messages.
6. **Doing what the user would read for** (P23, P25, P26, P27): a bot's answer closing a session's
   question, its project tools taking a `project` of its scope, resuming a session, the pause as a
   card.
7. **The bot's page** (variant A): the sidebar's Bots section and "New bot", the default bot at
   start, the conversation's cards, the rail's sections, the lines waiting; every motion of
   `docs/reference/gpui.md`; and the phone (P22), the same cards.
8. **The memory for a long life** (P13, P14): the note cap per day and the digest built again at
   each compaction, for a pinned session.
9. **The triage** (decision 23; P17, P29): the switch on the bot's page, its model, one call per
   *waits for you* line, wake / keep / drop with a reason, the Activity list, `Woken by the
   triage: <event>` in the conversation, its part in the Usage tab.

What the slice measures, for the next decisions: how many lines a scope makes, how many wakes
with and without the window and the triage, and the tokens each reads, how often the user still opens a session (the principle's own measure), how often
two bots meet on a session, and what a bot costs a day in the Usage tab, with and without the
triage.

## Later

- External sources (tracker mentions, chat tools), all arriving at a bot, which dispatches
  (decision 19): a routine with an event already reaches a session; a bot would be that session.
- A place in no project (P10), first for a personal bot.
- A summary written per session (P8), if the first slice shows the bot's own handoff is better.
- 0.7's changes to the memory for bots, from what the slice shows.

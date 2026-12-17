# Bots

A bot is someone the user talks to, who manages and can do the work. It is **its own object, not
a session**: it has a name, a look, a role, a mode, default models, a home project and a machine,
and a conversation. It is in no project's tree: it is nobody's parent and nobody's child, it
counts in no children cap, and the inactivity sweep never looks at it. The design is
`docs/research/bot.md`; this page says what is built.

## What it is made of

- **A row of `bots`** (`crates/flottille-core/src/store/bots.rs`): its settings.
- **An agent record of the same id** in `agents`: what the runner of every agent needs to run its
  process (its instructions, its tools, its ACP session, its mode). No list of sessions reads it
  (`agent.list`, the trees, the sidebar, the sweep, the caps, the other machines' lists of
  sessions).
- **Its conversation** is that record's events, as a session's are: the window draws it with the
  conversation of a session's page.

## Its process

It runs through the same runner as every agent (`docs/design.md` §4): ACP, bare mode, Flottille's
tools only, the gate on every call, judged in the bot's mode (Ask, Auto or Full), in the **main
checkout of its home project**, no worktree made. Its tools are a root's, but those it has no use
of yet: it launches no agent (`agent_launch`, `agent_send`, `agent_status`), answers none of the
gate's requests (they stay the user's), titles no session and reports to nobody. It has
`sessions`, and `agent_stop` for the sessions of its scope (below); `forge` and `tickets` when a
project of its scope declares a forge or a tracker.

Its process starts when it has something to answer and is released at rest, as an idle
session's.

## Its scope

A bot covers a free list of projects, or all, and **the scope is its leave**
(`docs/research/bot.md`, "Scope"). The home project is always in it; `all` follows the projects
as they are registered, on every machine of the user's, one added later included. **A new bot
covers all projects** (`docs/research/bot.md`, "The bot's page"); its settings narrow it.

- **`sessions`** lists the open root sessions of its scope, whoever opened them: each one's title,
  id, project, place and state, its ticket and its pull request; `project` lists one project's.
- **`session_read`, `session_send` and `agent_stop`** reach every root session of its scope, by
  its id or, with `project`, its title, **with no leave per pair asked of the user**: each call is
  judged in the bot's mode as a session's own (a read and a message as `docs/tools.md` judges them,
  a card in Ask, the judge in Auto, through in Full), and ending a session it did not launch is
  judged too instead of held for the user every time. Its conversation says `ended by the bot
  <name>`.
- **`forge` and `workspace`** take `project`, **`tickets`** takes `in_project` (its `project` is
  the tracker's): a project of its scope, acted on as from its main checkout, so that it closes a
  ticket or removes a workspace anywhere it works without asking a session to.
- **Outside it, refused before anything is asked**, with no request and nothing of that project
  listed: `refused: kit is not in this bot's scope (app, site): the user changes it in the bot's
  settings`.
- A child of another session stays refused, as it is to any session: a bot works on root
  sessions only. **Another bot is no session**: `session_read`, `session_send` and `agent_stop`
  refuse it (`refused: <id> is a bot, not a session: …`); a bot has no stop, and its conversation
  is the user's.
- **Machines are one**: a session of another machine is reached as one of this machine. The
  scope is checked here first (a session another machine lists, by its id or its title, whose
  project is out of it, is refused before anything is sent), and the signed call carries the
  bot's home and scope, so that the machine the session runs on judges it through the same code:
  no leave per pair there either, and a refusal for what is out of it. `sessions` lists the
  sessions other machines list, `on <machine>`, and a project only another machine has may be in
  the scope.
- **The gate's requests stay the user's**: a bot has no `approval_answer`, and what the gate holds
  for the user (a session's own requests, every base call) reaches the user as ever.

## Its instructions

Flottille's base, then the bot role's fixed part (`crates/flottille/roles/bot.md`), the cache
boundary, then where it works and the user's role text. The role starts **empty**: no template, no
preset; an empty role adds nothing. Its name, its look and its picture are never in them.

## Its questions

The decisions waiting for the user are the bot's own questions: its `ask`, as any root's
(`docs/tools.md`, "Answering an ask"). It goes to the user: `agent.asked` on the bot's record, an
entry of the inbox, a row of the notification centre that needs the user (`notifications.list`),
the phone told of it by its kind and ids only (`docs/remote.md`, "Notifications"). It is answered
with `agent.answer` naming the bot's id, as any ask, and the answer is the bot's next prompt, each
question quoted with its answer. A message the user writes to the bot answers every ask open, as
for a session. The reminder of what is unanswered reaches it once after its delay
(`docs/design.md` §5.2).

## Its notebook

The bot's own free-text working state, for itself: what it is in the middle of, why, what it waits
for, its next steps. No types. The user can read it and never has to.

- **One text per bot**, kept with its settings in the store, at most **8,000 characters**.
- **Written by the bot alone**, with its tool `notebook {action: read | write, text?}`
  (`docs/tools.md`, "The tree's tools"): `write` replaces the whole text; a text over the cap is
  refused, saying its size and the cap, so that the bot prunes, and the text kept is unchanged. No
  other agent has the tool, and no method writes it for the user.
- **In its context, after the cache boundary**, at the end of its own part of its instructions,
  never in the shared part, framed as its data (`<notebook>`). It is **given back only when its
  process starts**: after a restart, or on the new session of a compaction. A write goes to the
  store; the context keeps the copy it was given, so that its prompt cache holds.
- **`bot.notebook`** reads it (`docs/protocol.md`), on the bot's machine.

## Its helpers

One-shot helpers of its own, for a short read: a lookup, a summary, reading many files
(`docs/research/bot.md`, "Helpers"). A helper is **an agent of the bot's, not a session**.

- **Started with `helper {brief, model?, effort?}`** (`docs/tools.md`, "The tree's tools"),
  answered at once. Only a bot has the tool.
- **Where and on what**: in the main checkout of the bot's home project, through the same runner
  as every agent (bare mode, the gate on every call, in the bot's mode). Its model is the one
  given, else the bot's helper model (its settings), else the smallest of its provider when this
  machine's provider offers it, else the provider's default; its effort the one given, else its
  provider's default (the settings hold no effort yet).
- **Read only, in every mode**: it has a worker's tools less `ask` (no one answers a helper), and
  every call that writes (a file, a `run`, a commit, the forge, the tracker) is refused before
  anything is asked, with the flag a read-only routine's session has.
- **Counted in the home project's children cap**: above it, `helper` is refused with the cap's
  sentence, never queued.
- **Its held calls go to the user**, as an extension's agent's do: the bot answers none of the
  gate's requests, so it is never asked to.
- **Ended by its `report`**: the report is delivered to the bot as its next message ("Your
  helper … reported"), and the helper ends with its turn. **A turn that ends without a report
  ends it too** (once nothing waits for it: a request held for the user, a message queued), and
  the bot is told that it ended without a report, with its last message: a helper is never
  reminded and never waits.
- **No session**: it is its bot's child, in no list of sessions (`agent.list`, `agent.trees`, the
  sidebar, the lists other machines read). The bot's tree (`agent.tree`) has it, with `helper`, the
  first words of its brief.
- **Removing the bot ends its helpers**: they stop first, and their records go with the bot's.

In the window, a running helper is a quiet line over the bot's composer, the first words of its
brief; it unfolds and fades in as the helper starts, and folds away as it reports.

## Always on

There is no stop and no start. When its process dies, or its agent fails past what a restart
fixes, its state is `offline`, and it comes back by itself, on its own conversation, as a session
resumes after a death (`docs/design.md` §5.5). A daemon restart leaves it at rest. Only `bot.remove`
ends it, with its conversation and its settings. To make it stop working on something, the user
tells it.

## Its settings

- **Name**, one line of 40 characters at most.
- **Look**: a colour, an icon of the window's set, or a picture, kept as a 128 px square PNG and
  never sent to an agent.
- **Role**: what it may do alone, and what it asks first, as text.
- **Mode**: Ask, Auto or Full, the mode of new sessions when it is made.
- **Models**: of the sessions it launches (used by the step that launches them), of its helpers.
- **Home project**: the first registered when it is made.
- **Scope**: All projects, or a list of them, its home always among them ("Its scope").
- **Default**: the bot the window opens at start; one at most.

## Machines are one

A bot runs on one machine, chosen in its settings, this one by default (`docs/research/bot.md`,
"Machines are one"). It is chosen when the bot is made: New bot offers the user's machines that run
agents, and the command line makes it on another with `--machine`; the request goes to that
machine, signed and carried as any request. The settings say the machine it runs on. **Moving a
made bot to another machine is not built yet**: its conversation would have to travel with it, and
its agent's own session, which its provider keeps on the machine it ran on, cannot.

Every machine lists every bot (`bot.list`), as a session of another machine is shown: a runner
tells the machines it links to its bots, light (name, look, state, home, mode, default), never its
conversation, its role or its picture, which are read from its machine when they are shown. Its
methods go to its machine. While its machine is off, it is `offline` everywhere it is shown, and
what waits for it waits there; it comes back by itself with its machine.

## In the window

- A **"Bots" section heads the sidebar**, above the projects: one row per bot, its avatar and name
  and its state (in a turn, at rest, offline); "New bot" at its end. It folds as the others do.
- **New bot** asks a name, a look (a colour, an icon, or a picture of the user's) and the role, an
  empty field whose placeholder is `What this bot may do alone, and what it asks you first`; and
  the machine it runs on, when the user has more than one that runs agents. A picture chosen is
  shrunk by the window to the 128 px square before it is sent, so a large file reaches another
  machine; one over 2000 px on a side, or one that cannot be read, is refused with its reason.
- **Its page is its conversation**: the header says its avatar, its name and its state; the
  messages; the composer.
- **Its "⋯"**: Settings… (name, role, mode, models, home project, scope, look, and the machine it
  runs on; its home is one of the projects of its machine, read there), Notebook (its notebook, read only, scrolled in the kit's dialog, read from its machine;
  nothing of it is on its page), Mark as default, Remove bot… (the one confirmation). No Stop, no Start. Save sends only what
  changed.
- **Its scope in its settings**: "All projects", or, unticked, a checkbox per project, the home
  project checked and disabled, its tooltip saying why (`The home project is always in the
  scope`). The list unfolds when "All projects" is unticked and folds away when it is ticked.
- **Its questions** are the real ask card in its conversation: its options, several questions,
  "Something else…". The bell gathers them with every other notification, grouped under the
  bot's avatar and name, and a click opens its page; its row in the section says how many wait.
- **Its page has no mode, model or compaction control**: they are its settings' business.
- **The default bot opens at start**; with no bot, the window opens as it did.

## In the Usage tab

Each bot is a part of its own: its turns are of the purpose `bot`, and the split by session names
it by its name.

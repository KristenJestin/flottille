# Bots

**A bot manages; its sessions do the work** (`docs/research/bot.md`, "Decided", 39). What a bot is
for is its role's business: a manager of a project, a reviewer, a watcher of the forge. Whatever its
role, a bot knows what its role needs (the tracker, what runs, what waits, the user's decisions,
the memory), delegates the work to sessions and checks it, does little itself, and tells the user
only what needs them. A manager, for example, orders the work, launches a session per piece of it,
checks what comes back and merges it. **The sessions are the teams**: each gets one piece of work
and has every tool to do it (its own workspace, its helpers for the code, the tests and the
review, its pull request), reports to the bot, asks it its questions, and cleans up once its work
is merged. The user can look into any session or write to it. **The user talks to the bot.**

A bot is **its own object, not a session**: it has a name, a look, a role, a mode, default
models, a scope and a machine, and a conversation; it has no project of its own. It is in no project's tree: it is
nobody's parent and nobody's child, it counts in no helpers cap, and the inactivity sweep never
looks at it. The design is `docs/research/bot.md`; this page says what is built.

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
tools only, the gate on every call, judged in the bot's mode (Ask, Auto or Full), in **a folder of its own** under Flottille's data
(`$XDG_DATA_HOME/flottille/bots/<id>/`, made with the bot and removed with it), never a project's
checkout (`docs/research/bot.md`, "Decided": no home project). Any work in a project goes through
the sessions it launches. Its tools are a root's, but those it has no use
of: it follows no helper (`agent_status`; `agent_launch` starts sessions, "The sessions it
launches", and its short reads, whose questions it answers with `agent_send`, "Its agents"), answers none of the gate's requests (they stay the user's), titles no
session and reports to nobody. It has no project of its own, so what acts on the agent's own project
is not listed to it either (`tasks`, `setup`, `skills`, `commands`, `skill_read`), and its `project` lists
the user's machines, says what was done and reads the rules of its projects, alone. It has `sessions`, and `agent_stop` for the sessions of its scope
(below); `bot_create`, the bots it creates ("The bots it creates"); `bots` and `bot_send`, the
user's other bots ("Bots between them"); `forge` and `tickets` when
a project of its scope declares a forge or a tracker, or is another machine's ("Its scope").

Its process starts when it has something to answer and is released at rest, as an idle
session's.

**Its tools of work are at the margin.** It keeps `run`, the file writes and `workspace`, judged
as any session's, but they are not its way of working: its instructions (`roles/bot.md`) tell it
to launch one session per piece of work, with its own workspace, in order of priority and within
the limits its role sets (how many sessions at once, the rest waiting its turn), to answer a
session's `ask` itself when it can and ask the user only when the decision is theirs, to check the
result and never redo it, to ask the session to fix or to clean up, and to use those tools only to
unblock what went wrong (a stuck workspace, a session that died mid-way), never for the work
itself nor as routine housekeeping. Before an action that would lose anything (a workspace whose
work is on no remote), it tells the user first and lets them decide.

**Reading is not work** (#2130). To understand, a bot reads itself: a file or a folder the user
points to, a file of a project of its scope, a log, with `fs_read`, `fs_list` and `search`,
judged by the gate in its mode as any agent's read. A read that names a project of its scope
(`project`, as `forge` takes it), or a full path in one (`~` is the home; of nested projects, the
deepest), is made in that project's main checkout, exactly as that project's sessions read there:
what passes for them passes, what they are asked for (a sensitive place, a link that leads out of
the project) is asked for. A full path anywhere else is outside its folder, asked for as any read
outside a place (the user's card in Ask, the judge in Auto). A `project` out of its scope, or a
`search` whose `repository` is a folder of no project of its scope, is refused. A project of its
scope that lives on another machine is read there, by its name, as one of this machine is ("Its
scope"); a full path is always this machine's.
Its instructions say it in one line; a long read goes to a helper. It still never writes the work
itself.

## What the user sees

A bot thinks and acts in every turn, but **it speaks to the user only through `tell {text}`**
(`docs/research/bot.md`, "Decided", 40; `docs/tools.md`, "The tree's tools").

- **A `tell` is its message**: an event of its conversation (`agent.told`, `docs/events.md`),
  rendered as any agent message is (Markdown whole: headings, lists, tables, code, Mermaid,
  links), with a row of the notification centre (`told`, ringing as a report does), read as it
  arrives when the bot's page is in front in a focused window, on any machine, the user at it (an
  input in the last two minutes); the desktop and the phone say the bot's messages as one
  (`docs/design.md`, §10 and §11). A message and a question of the bot in one turn, within a
  minute, make one sound (§11). Nothing else of the bot notifies: a turn that ends with text and
  no `tell` rings nothing.
- **Everything else is its work**: its steps and tool calls, its thoughts, the text it ends a turn
  with, what woke it (a session's report, one of its agents', a task that does not move), the memory it
  was given and the messages it sends to sessions. They are kept in its conversation's record, and its page hides them unless
  **Show its work** is on (its "⋯", remembered per bot: `show_work`, `bot.set`). The user's own
  messages, its questions' cards, its tasks' cards and Flottille's lines stay in sight.
- **The user's message comes first**: it goes ahead of every delivery waiting for the bot (a
  session's report, a wake), read first in the prompt that takes them. One that reaches it in the
  middle of a turn is taken at once: the step under way is cut, as a session's Send now cuts it,
  and the message enters now, ahead of what else waits (#2118). It is never queued: no Send now,
  Edit or Cancel under it in the window or on the phone, it reads as sent, saying `Sending…` until
  the bot read it (`Tidying its memory, reads this right after` while it waits for that, "Its
  compaction"), and the bot's face listens (the expression of a turn), on its
  row as on its page, from the moment it is sent. **An answer to one of its questions is the same
  thing** (#2439): taken at once, the step cut, with nothing to change under it. Its instructions tell it to answer it first with `tell`, even briefly, then carry on.
- **It never leaves the user unanswered**: a turn that took a message of the user's and ends
  without a `tell`, nor a question of its to the user (`ask`, whose card reaches them), is reminded once (`You did not answer the user: answer with tell.`, a delivery
  of `tell-reminder`); when the turn of that reminder ends without one too, its last message is
  told for it (`fallback`). A turn cancelled or failed decides nothing. Where it stands is kept
  with the bot in the store (`owed`), so a restart of the daemon forgets no message of the user's.
- **When to tell** is in its instructions (`roles/bot.md`): what needs the user (a product
  decision, a question it cannot answer from the ticket, the docs, the decisions or the code), a
  failure it cannot fix alone, something usable delivered (a merge, a milestone done), and what the
  user asked to be told. Its role tunes the threshold in the user's words ("tell me only what
  needs me").

## Its scope

A bot covers a free list of projects, or all, and **the scope is its leave**
(`docs/research/bot.md`, "Scope"): `all`, or a list of one or more projects, none forced; an empty
list is refused (`a bot covers at least one project, or all`). `all` follows the projects
as they are registered, on every machine of the user's, one added later included. **A new bot
covers all projects** (`docs/research/bot.md`, "The bot's page"); its settings narrow it.

- **It works on the user's sessions**: the roots the user opened, or a
  bot launched for them, whoever opened them. A session another session launched, its helper or its
  child session, is that session's (its Agents panel), never the bot's: `sessions` does not
  list it, `bot_task` attaches none, and `session_read`, `session_send` and `agent_stop` refuse it
  (`refused: <id> is a session another session launched: …`).
- **`sessions`** lists the open sessions of the user's of its scope: each one's title, id,
  project, place and state, its ticket and its pull request; `project` lists one project's.
- **`session_read`, `session_send` and `agent_stop`** reach every session of the user's of its
  scope, by its id or, with `project`, its title, **with no leave per pair asked of the user**. A
  read asks nothing in Auto and Full, the scope being its leave, and is a card in Ask. A message
  and an end are judged in the bot's mode as a session's own (a message as `docs/tools.md` judges
  it, a card in Ask, the judge in Auto, through in Full), and ending a session it did not launch
  is judged too instead of held for the user every time. Its conversation says `ended by the bot
  <name>`.
- **`agent_launch`** takes `project`, a project of its scope: the launch is judged in the bot's
  mode as one of its own project would be (a card in Ask, the judge in Auto, through in Full), never held for
  the user every time as a session's launch in another project is, and the session takes the bot's
  mode there ("The sessions it launches").
- **`forge`, `workspace` and `routine`** take `project`, **`tickets`** takes `in_project` (its `project` is
  the tracker's): a project of its scope, acted on as from its main checkout, so that it can close a
  ticket or unblock a stuck workspace anywhere it works. Its own sessions remove their workspaces
  themselves once their work is merged; a removal is the bot's only to unblock what went wrong
  ("Its process").
- **`review` and `run`** take `project`, **`vault`** takes `in_project` (its `project` says whose an
  entry is) (#2220): the review of a pull request of that project, its findings coming to the bot;
  a line or a task run in its main checkout; the entries it sees, and an entry asked for it. A git
  line in a workspace of its scope that names no project is checked as that workspace's project's
  (`docs/tools.md`).
- **`project {"action": "machines"}`** lists the user's machines, whose names `agent_launch` and
  `bot_create` take as `machine`, and the accounts of their programs, which `agent_launch` takes as
  `account` (`docs/tools.md`, "The project"): it is of no project.
- **`project {"action": "done"}`** says what was done in its scope, or in one `project` of it, between
  two days ([`done.md`](done.md)): a read, which a routine asks with no more than its brief.
- **`project {"action": "rules"}`** reads the rules of a project of its scope ("The rules of its
  projects").
- **A project when a call names none**: `forge`, `tickets`, `workspace`, `routine`, `vault`,
  `agent_launch`, a `review` of a pull request and a task's `run` take the only project of its scope when it has one; otherwise the call is refused
  before anything is asked, with the projects it may name (`refused: name the project: one of app,
  wiki`). No hidden default.
- **Outside it, refused before anything is asked**, with no request and nothing of that project
  listed: `refused: kit is not in this bot's scope (app, site): the user changes it in the bot's
  settings`.
- A helper of another session stays refused, as it is to any session: a bot works on root
  sessions only. **Another bot is no session**: `session_read`, `session_send` and `agent_stop`
  refuse it (`refused: <id> is a bot, not a session: …`); a bot has no stop, and its conversation
  is the user's.
- **Machines are one**: a session of another machine is reached as one of this machine. The
  scope is checked here first (a session another machine lists, by its id or its title, whose
  project is out of it, is refused before anything is sent), and the signed call carries the
  bot's scope, so that the machine the session runs on judges it through the same code:
  no leave per pair there either, and a refusal for what is out of it. `sessions` lists the
  sessions other machines list, `on <machine>`, and a project only another machine has may be in
  the scope.
  **A session it launched is of the project it named**, whatever the machine it runs on calls it
  (a project is recognised there by its repositories, `docs/remote.md`, "Which project"): it is
  listed, read, written to and ended there while that project is of the scope (#2519).
  **A call that names such a project** (#2171: every tool above that takes `project`, or
  `in_project`, and acts in its main checkout, with no list of its own for another machine) goes
  to the machine that lists it and is played there as it is here, in that project's main
  checkout, judged by that machine's gate in the bot's scope and mode; its answer comes back as a
  local one (its pictures too, and a long result kept here for `run_status`), and a call held
  there is a card of the user's as any, played once allowed. A file it shows (`web` `show_link`)
  or whose path it writes after reading it there is that machine's too (#2180, `docs/tools.md`,
  "Showing a link", "A path in the message"). A name
  alone is the bot's own machine's project when it has one. When it has none and several others
  do, they are one project when their repositories have the same remotes (`docs/remote.md`, "The
  same project"); otherwise the call is refused, naming the machines, until the bot says which
  with `machine`, which every one of these tools takes beside `project`. A call that names a
  runner without the project, when the bot's machine has it, is refused saying the way (#2516): an
  `agent_launch` with that `machine` takes the project there, code and settings, nothing added by
  hand; its commits come back here to be pushed, and for sessions that open their pull requests
  there the user adds the project on that machine. While its machine is off the call is refused, saying so
  (`refused: server is offline since 22:14: the project site runs there, and cannot be reached
  now; call again once server is back`). A bot has `forge` and `tickets` as soon as its scope
  covers a project of another machine: whether that project declares a forge or a tracker, its
  machine alone knows, and answers. A routine it makes there is its own and wakes it, and a watch
  made there for one of its tasks is listed by the task and ends with it.
  **A session or an agent of the bot in such a project** (#2185) is started there by the same
  `agent_launch`, every argument of it taken (`workspace`, `new_workspace`, `base`, `branch`…): in the
  project's own checkout, nothing sent, judged by that machine's gate in the bot's scope and mode,
  on the models of the bot's settings, its brief completed with its task's handoff. It is then the
  bot's as one launched with `machine` is: attached to its task, in its Agents or its sessions, its
  report, its question, its end and its failure waking the bot through the link
  (`docs/remote.md`, "A project of another machine").
- **The gate's requests stay the user's**: a bot has no `approval_answer`, and what the gate holds
  for the user (a session's own requests, every base call) reaches the user as ever.

## The rules of its projects

A bot has no project of its own, so its instructions hold the global rules alone
(`docs/projects.md`, "Rules"). The rules of each project it acts in come to it (#2350), by one
mechanism for every tool that acts in a project it names (`forge`, `tickets`, `workspace`,
`routine`, `vault`, `review`, `run`, the reads) and for `agent_launch`:

- **With its first call there**, the answer ends with `# The rules of app`: whether they add to the
  global rules or stand alone (the global ones do not hold there), the project's own text, then the
  names of the rule files of its repositories (`AGENTS.md`, `CLAUDE.md`), each with the `fs_read`
  that reads it. The global rules are not repeated. A project with no text and no rule file of its
  own brings nothing.
- **Once per project and process**: a restart and the new session of a compaction are given them
  again. Changed since, they come again with the next answer, which says so.
- **Before its first write**: when the first call that would bring them writes (one the gate would
  hold for the judge or the user in Ask, or the launch of a session), it is answered with the rules
  in place of being done (`not done yet: this is your first write in app, …`), and nothing is asked
  of the user. Made again, it is judged as ever.
- **`project {"action": "rules", "project": "app"}`** reads them, for any project of its scope.
- **They win over what it noted**: its role says that they come by themselves, and that it never
  copies them into its notebook or its memory.
- **Machines are one**: a project another machine has brings its rules the same way. That machine
  says them (`project-rules`, a daemon's own call, before a first write; the digest of the rules in
  each answer), and the bot's machine keeps what it was given. A machine of before says nothing of
  them, and its answers come without.

A tool that names a project only to find a session by its title (`sessions`, `session_read`,
`session_send`) brings none.

## The sessions it launches

A bot launches real root sessions, the user's own: `agent_launch {"kind": "session", "title",
"brief", project?, workspace? | new_workspace? + base, machine? + base}` (`docs/tools.md`, "Sessions an agent
starts"), the bot as their parent (`led_by`). **Every session a bot launches is its child**
(#2121): the kind of before that let a session go is refused, whatever its role or a
reason says (`refused: every session a bot launches is its child; the user starts a session of their
own from the window`). `helper` starts one of its agents,
a short read, no session ("Its agents"). **It says where a session in a new
workspace, or on another machine, starts** (`base`: `docs/tools.md`, "Where a
session starts"), each time: the project's base branch, fetched, a branch it names, or the project's
main checkout `"as it is"`, since it has no place of its own; one that does not say it is refused
with the choices, and with what that checkout is on and how far behind its base. A session it
launches is a root of its project, listed in the bot's page and not in the list at the left (#2679),
the user's to talk to, with the same page as any session, which opens over the bot's (#2685,
below); it runs on the bot's session model, on the provider its settings
name with it (the bot's own when they name none), unless the launch names a model or a provider; once
its user gave it a list of models, on one of those ("The models it may use").

**It opens over its bot's page** (#2685), whatever leads to it: its row, a card of the talk, a
notification, the switcher, `flottille open`. It is in a panel of 720 px at the right, which slides
in; the bot's page stays there and alive, and the user writes in either. On a page of 1280 px or more the
panel stands beside the bot's, whose work gives its room first; on a smaller one it is over it
(`docs/reference/gpui.md`, "Two pages at once"). Its header says its bot before its title; Escape,
the mouse's back button, Alt+Left and its cross close it, and the focus goes back where it was. Escape in a
field whose agent works interrupts that agent first, as anywhere. Another
session of the bot takes its place; what the session launched opens there too, one step further. Both
are in front of the user: neither rings, and what each says is read. A session
of the user's own opens alone. It is the same for a bot, or a session, of another machine.

### All its sessions

**All of them are in one list** (#2689), which **All its sessions**, first in its page's "⋯" and its row's
menu, opens in that same panel: those that wait for the user, at work, at rest and done, each part with
its count and folded by its heading, the last first. A line says its title, the task it is for when that
is not the same words (`For “Make the export test reliable”`), its machine when it is not the bot's, and,
at rest or done, when (`16:12`, `Mon`, `12 Dec`). One of no task is there as any. What is listed and in
what order is the daemon's to say (`bot.sessions`, `docs/protocol.md`), ended ones however old; it is
read again at each thing that happens. A field at the top finds one by its title. A click opens it in the
panel's place, its header's arrow, the mouse's Back button and Alt+Left leading back to the list as it
was left; the cross and Escape close the panel. One that ended is taken up again from its page
(**Resume**), as any. A run of its routines is its routine's, and is not there until it waits for the user.
A bot of a machine of before 0.8 has those this window knows of, with no task.

- **It wakes the bot only when its work ends**: its `report` (at the end of its turn, or
  after a minute when it goes on: `docs/tools.md`, "Following a session"), its `ask` (the question goes to the
  bot, which answers it with `session_send` or asks the user), its end, and its failure (a turn
  that fails, its agent down, a quota). **A turn that ends with neither wakes nobody**, nor does a
  request of the gate's, which is the user's.
- **The idle reminder**: a turn with neither a report nor a question, with nothing left to wait
  for ("What it waits for", below), counts. Once the session has sat
  idle **10 minutes** after it, it is reminded once to end with `report` or `ask`; the next such
  turn wakes the bot, `went idle without reporting`, with the user's own messages to it since it
  went quiet and its last message. The user's messages keep the count (the wake says them); a
  report, made at the end of the turn or in the middle of it, a question or a message of the bot's
  starts it again.
- **What it waits for** (#2231): a session that waits is not idle, so it is neither reminded nor
  said idle. One rule (`going_on.rs`), the same for the session, its helpers and its child sessions,
  whatever machine runs each: **an agent goes on while it is in a turn, or itself waits for
  something that will end and wake it**.
  - What ends: what it follows (a pull request, a ticket, a run, its own `wake`, however far), watched here or by
    another machine for it; the answer to its question, to a request held (here or on another
    machine: `waiting for approval #12 on server`) or to a vault ask; a task
    of its running, for six hours at most; its agents and its child sessions that go on by this same rule.
  - What never ends is no wait: a server (a task with `serve`, a run that is ready and stays). A
    free line, whose end nobody knows, counts for ten minutes from its start, the longest a call may
    wait for one. The bot is told what still runs: `went idle without reporting (its server `web`
    still running)`.
  - A helper at rest that waits for nothing, or for its own parent's answer, is no wait for that
    parent. Two agents that wait on each other wait for nothing.
  - What can no longer come is no wait: when what it follows cannot be read (its source failing for
    30 minutes, signed out for one; its repository no longer declared; the item removed), it is told once, and it counts again
    once it is read. When what it followed ends without a word to it (the user cancels the
    subscription), it is reminded as any that waits for nothing. Nor is anything of a machine that
    left the user's, or that no longer runs agents; one that is off is still waited for.
  - A notice queued for its next turn (its mode, its tools, that the user resumed it) wakes
    nobody, and is no wait.
  - The bot reads it on the session's line of `sessions` (`waiting for #12: checks`), whatever
    machine runs it. The waits of a quiet session are looked at once a minute.
- **It may be done and wait for the bot's own act** (a merge): it says so with its report,
  `report {text, waits_for: "merge #12"}`. The wake says it once (`It is done and waits for you:
  merge #12.`), its line too, and nothing more is said of it, the user's messages to it included,
  until new work is delivered to it (the bot's `session_send`, the news of what it follows). A
  compaction, a restart and a status of its helpers are no new work: it still waits.
- **It never ends with the bot**: "The pilot ends" (`docs/tools.md`) does not apply, a bot never
  stops, and **removing the bot leaves its sessions as they are**, at rest: nothing is said to
  them, they record no bot and no launcher any more (plain sessions of the user's: no reminder,
  nothing refused for a bot), and a question still open to it goes to the user. A child session of
  it on another machine is released there by the same code, once that machine is told (kept for it
  while it is off).
- **Nothing to take**: `agent.detach` refuses a bot's session, which is the user's already; the relation
  is only who hears of its end.
- **What stays**: the user writes to it directly, as to any session; "no chain without the user"
  (a session the bot launched starts one of its own only as base); the fifty-message pause between
  it and the bot without the user.
- **It works for the bot** (#2049): its instructions say it works for the bot by its name, that
  its result goes to the bot with `report` and its questions with `ask`, and that the user may
  look in or write to it but is not the one it addresses: the text of its turns is a short work
  log, since the bot reads only its `report`, its `ask`, its end and its failure. When the user
  writes to it, it answers them, as any session does. It is told how it works: the workspace made
  with it is its own, it organises the work with its own helpers (the code, the tests, the
  review), and it removes its workspace once its work is merged (the bot's side: "Its
  instructions", #2050).
- **It is never given About you** (the user's name, how to refer to them, what every agent should
  know): the bot keeps it, being the one that talks to the user. The rules (How to work, the
  project's own rules and files) reach it as any session.
- **The bot is named in it by its name alone**, as one names a colleague, never by an agent id:
  its first message, `Ada started this session for the user with this message:`, where its
  questions go (`the parent of this session is the bot Ada`), and each of the bot's messages (`Ada wrote
  to this session:`), which the window shows `from Ada`. A session that does not work for the bot
  (the user opened it, or it is another bot's child) is told once, under the bot's first message to
  it, who the bot is and how an answer reaches it: `Ada is the user's bot: it manages work for
  them. It is not written to (session_send does not reach a bot) and this session does not wake
  it: answer here, in your turn, where the user sees it and Ada reads it with session_read. What
  only the user can decide still goes to the user.` (#2113). Told once: a session whose earlier
  message from that name ends with that line, whole, is not told again ("Bot" and "Release Bot"
  are each told; a bot renamed is told under its new name). The window, the phone, `session_read` and the judge
  show the bot's words without it. A `session_send` to a bot's name or id is refused as a bot's, never
  as "no session", and says the way there is: `report` and `ask` for the bot's child session. A bot of another machine is named as that machine lists it, in the same words.
- **Two bots on one session**: no lock. Each writes when it wants with `session_send`, the messages
  queue as any message does, each delivered under the line naming its sender, and `session_read`
  shows each the other's message, framed as that bot's (`docs/tools.md`, "Sessions that read each
  other"). Only the bot that launched a session is woken by it.
- **Machines are one**: with `machine`, it launches on another machine as any root does, in a
  new workspace of the project it names that starts where the launch says (`"as it is"` being that
  project's main checkout here, since it has no place of its own to copy), the
  project made there when that machine lacks it (`docs/remote.md`, "Which project"), or, in a
  project only another machine has, in that project itself ("Its scope"); the
  launch says its caller is a bot, so that the machine the session runs on wakes it through the
  link by the same rules, its reminder included.

## The bots it creates

A bot creates a bot as the user does with New bot (`docs/research/bot.md`, "Decided", 38):
`bot_create {name, instructions, scope?, mode?, provider?, model?, effort?, look?, first_message?, machine?}`
(`docs/tools.md`, "The tree's tools") calls the very method New bot calls (`bot.create`), no
second path, and is answered at once, judged in its mode (a card in Ask, the judge in Auto, through
in Full), as a launch in a project of its scope is.

- **The bot it creates is the user's own**: in the user's bots list, the user's to talk to, change
  or remove, as any bot the user made. It has no parent (a bot is the parent of nothing), and it
  knows nothing of the one that made it: its conversation says once, first, `Created by Ada`
  (`bot.created_by`), and nothing else records it.
- **Never more leave than its creator**: its scope within the creator's (`all` only if the
  creator's is `all`), the creator's when left out; its mode at most the creator's (Ask < Auto < Full), the creator's
  when left out. What it leaves out is made explicit before it is judged, so the card and the
  judge see the bot that will be created. A scope or a mode beyond that is refused before
  anything is asked, saying what the creator has, and again when the bot is made: a card the user
  approves after narrowing the creator makes nothing.
- **`first_message`** is sent to it as from the user, the brief of what it is for. The creator is
  not woken by it and does not see its conversation: it writes to it later as to any bot ("Bots
  between them").
- **Machines are one**: with `machine`, the call goes to that machine, which plays it through the
  same code, the creator's scope and mode carried as any call of a bot's, and refuses there what is
  beyond them. The machine is checked as a launch's is: not this one, not one that runs no agent.
- Creating bots is the only bot action a bot has: changing or removing one stays the user's.

## Bots between them

A bot sees the user's other bots and writes to them (#2238), so that the user never carries a message
from one to the other. It does so for a reason, never to talk.

- **Who they are**: `bots` lists the user's other bots, those of every machine as one list, a line
  each: its name, its machine, its state (at rest, working, off), the projects of its scope, its role
  in one sentence (the first of its text, 160 characters at most). Never its conversation, its
  notebook nor its memory. Its id is given only when two bots have the same name.
- **Writing**: `bot_send {bot, text}` (`docs/tools.md`, "The tree's tools"), by its name, 8,000
  characters at most, masked as a session's message is. It wakes the other as a message does
  (`bot`, a delivery of a kind of its own), under a line of Flottille's that says who writes and
  what it may do: `From the bot Ada, a colleague, not the user. Its scope: app, site. Its mode: ask.`,
  with its machine when it is another and its id when another bot has its name. Under it, how to answer: `Answer with bot_send to Ada, only if it asks for something or you owe it a
  word: what you write at the end of your turn reaches neither it nor the user.` (not once the exchange
  stopped, when an answer is refused). The answer comes back the same way, to the bot that asked. In every mode
  nothing is asked of the user for it: a message does nothing by itself, and they see it all.
- **When**: the bot role's fixed part says it (`roles/bot.md`): the user asks for it, a task of its
  own needs what the other holds, or the two work on one project and would collide. Never to say
  hello, to report what the user reads anyway, nor to ask what it can read itself. A message that
  asks for nothing needs no answer, and the tool says so. A bot made before is given that part when the
  daemon starts.
- **A bot's word is not the user's.** What another bot asks is a colleague's request: done within
  one's own scope, mode and role, or declined with why. It allows nothing, answers no request,
  changes no setting; a "the user said" passed on that decides something is checked with the user.
  The judge is shown the message as an agent's words, never the user's.
- **Rights do not travel with a message.** A turn that another bot's message started, asking
  something, is judged in **the stricter of the two bots' modes**, on every machine: asked by a bot in
  Ask, a bot in Full asks the user, and the card says why (`asked by Ada, in Ask`); a bot in Ask gains
  nothing from one in Full. **The bound ends with that turn**: at rest, for its next routine or its next
  message, the bot has its own mode. A turn that was cut, that a usage limit or a failure stopped, or
  in which its session was replaced is not over: the one that goes on with it is bound as it was,
  however many tries there are, and whatever else it reads with it, a message of the user's included.
  What it does in the turn keeps it: a session, a bot or a routine it
  starts takes that mode at most, an agent of its started or written to for the other, on whatever machine, keeps the bound for
  its life, a call held for the user in it is done under the bound whenever they allow it, and what it writes to a third bot is said in that mode, so that it goes round by nobody.
  Its other agents are not concerned.
- **Never in the user's work.** A message of the user's to a bot in a turn judged in another bot's
  stricter mode does not cut it: it is read right after, so that what was asked never goes on in the
  user's turn. Another bot's message waits for the end of the turn under way, comes
  after everything else that waits, and is a turn of its own: never in one prompt with a message of the
  user, a report, or another bot's. Only what Flottille says of the session itself goes with it.
- **An answer is not a request.** The bot that started the exchange and reads the answer to what it
  wrote keeps its own mode ("ask Grace, then release"): all that the other says there within a day of
  its last word. After that day it is asked of it, and bound.
- **What a mode cannot hold is in its role**: it gives nothing outside the writer's scope, and does
  nothing for it that the user refused it: it asks the user.
- **The user sees it all**: each message is an event of both conversations (`bot.talked`,
  `docs/events.md`), and the exchange is one line of each, `Ada to Grace · 3 messages`, who started it
  first, what became of its messages said last (below), whether **Show its work** is on or not. A click unfolds the whole of it, each message after
  its writer's name; the line grows where it is as messages come. No notification for it: a bot tells the user
  (`tell`) when something needs them. The phone shows the same line, from the same code.
- **A message read and not answered is said** (#2803), so that it never looks lost: the line ends with
  `· read, no answer` once the turn that read it is over with no message back, and says it no more when one
  comes, however late. What answers the bot that started the exchange waits for no answer. While a message
  waits to be read (its reader is in a turn, off, at its usage limit, or on a machine that is off), the
  line says `· waits to be read` (`· 2 wait to be read`), which comes first. A turn that a usage limit
  refused, or that failed, has read nothing yet. One whose reader is removed before it read it is said `(not
  received)`. For every provider and across machines: the reader's machine tells the writer's, kept
  until it takes it; a machine of before says nothing, and neither does the line.
- **Nobody is reminded of it.** Nothing says whether a message asks for something but its words: a
  reminder would wake a bot for each "it is out", and have it answer for the sake of it. The reminder of a
  message of the user's ("What the user sees") does not serve either: it ends by telling the user the bot's
  last words, which are not for them here.
- **No endless talk.** An exchange stops at **6 messages** with no progress between: nothing of the
  user (a message or an answer to one of the two), no change of a task of theirs (an update that
  changes nothing is none). And whatever moves, two bots stop at **20 messages** since the user's last
  word to either. The last message says that it stops, the next is refused, and the bot that started
  it owes the user where it stands, reminded as for a message of theirs left unanswered ("What the
  user sees"). A word of the user's starts both counts again, a change of a task the first alone, and
  so does an hour of silence, once the last message was answered. Two bots on two machines each count
  what their own user and tasks do, and say it with their next message.
- **An exchange keeps its identity**, its start and its number of messages, whatever starts a count
  again: a question and its answer hours later are one line. It ends when it stopped, or after a day
  of silence with nothing unanswered: a message of the bot that started it with none since, or one that
  waits for a machine. Silence changes nothing of one unanswered, so nothing piles up for a machine
  that is off.
- **Set apart**: every bot may write to every other. One switch in a bot's settings, **Talks with your
  other bots** (`flottille bot set --apart on|off`, `bot.set`'s `apart`), sets it apart: it then
  writes to none and takes no message of theirs, and each is told so (`refused: Grace takes no
  message of other bots: the user set it apart from them`).
- **Machines are one**: a bot of another machine is listed and written to as one of this machine. Its
  machine takes the message through the same code, once however often it is sent. While that machine
  is off the message is kept here, sent once it is back, and the sender is told so; one refused then
  is said to the bot that wrote it, as is one dropped after 30 days. What a bot wrote never leaves once
  it is removed or set apart. A bot off on its own machine is brought back for it. A machine of
  before, which knows nothing of it, is said to need updating, and so is its bot's line in `bots`.
- **Sessions are not concerned**: a session answers its bot with `report` and `ask`; `session_send`
  reaches no bot.

## Its tasks

The bot's own tracking of the work under way, and the user's view of where things stand
(`docs/research/bot.md`, "Tasks"). **The bot alone makes and moves them**; the user never makes,
edits or closes one. A task belongs to exactly one bot, is never shared nor given to another, and is
ephemeral: work carried to its end, blocked a few days at most. What is meant to wait long is no
task, but a note, a memory or a routine.

- **Kept in the store with the bot** (`bot_tasks`): its title, its state (`to do`, `in progress`,
  `waiting for you`, `done`, `dropped`), its sessions, its pull requests, its tickets, its
  proof, its reason when dropped, whom it waits for, its times. Removing the bot removes them.
- **Whom it waits for** (#2614), other than the user: a review, a colleague's answer. The bot says it
  with `waits_for`, one or more names, and `why`, what for in a few words, and Flottille keeps since
  when; the same said again lasts since it was first said, and anything else is a new wait. The card,
  the rail, the phone and `flottille bot tasks` say it in the words and with the mark of a session
  that waits for someone (`docs/design.md` §10, "Blocked by others"): `Waits for Maya · review of
  #123`, the person's silhouette, the `away` ink, and never `In progress` meanwhile; the names are
  whole, what for is what is cut. It is taken off as the bot says the task's state again
  (`in_progress`, `done`, `dropped`…), or gives no name. **`waiting for you` is the user's alone**: a
  task that waits for both keeps both, the user first. The bot's word alone counts: a session of the
  task that waits for someone says it on its own row, and changes nothing of the task. On the wire and
  in the store the state stays `in_progress`, `waits_for` beside it, so that a client or a machine of
  before reads `In progress`. A session waits by itself, from what it follows; a task, as its bot says.
- **Few tasks, one per subject the user would name** (#2126): a task holds one or more tickets and
  pull requests (`bot_task` `pull` and `ticket` add one, `remove` takes one off), and its watches.
  **A ticket or a pull request is in one open task at most**: adding it to a second is refused,
  naming the task that has it (`refused: ABC-12 is in "Admin dashboards": add to it`).
  **The address, the number and the key of one are one** (#2622), in a task and between two: a
  number alone is of the repository its session's pull request says, else of the only repository of
  the task's project (its tracker's for a ticket); when nothing says it, two tasks may hold it, once
  by its number and once by its address. Two tasks that held one under two names before keep it;
  only the next one is refused. **Every client says it short**, whatever the bot gave: `#12`,
  `ABC-12`, or `api #12` when its project has several repositories (or the task holds the same number of
  another one), its address for the click (`refs`, `bot.tasks`). What the bot gave is kept as it gave it. The bot's
  instructions say it: reuse the task of a subject before creating one.
- **A bot's watch belongs to a task**: its `forge` or `tickets` `subscribe` names `task`, one of its
  open tasks; without one it is refused (`refused: a watch of yours belongs to a task: name it, or
  create one`), checked on the bot's machine before anything is read. A recurring watch with no
  work behind it is a routine. **A task that ends** (done or dropped) **ends its watches**; the
  task lists them (`watches`, `bot.tasks`), and its card shows its tickets, pull requests and
  watches.
- **The tool** `bot_task {action: add | update | attach | detach | reopen, …}` (`docs/tools.md`, "The
  tree's tools"), answered at once: `done` is refused without its `proof`, `dropped` without its
  `reason`, another bot's task always. A task done or dropped changes only with `reopen`, which
  puts it back in the list.
- **Its proof** (#2224) is one of four, given as `proof`: **a link** (a merged pull request, a green
  run, a closed ticket); **a file** by its full path, checked as a path of the bot's message is
  (`docs/tools.md`, "A path in the message"): in the main checkout or any workspace of a project of
  its scope, as for a session of that project; anywhere else by the very check its reads go through,
  what a read would be asked for being refused, since a proof asks nobody, and passing in Full; **the report of a
  session** of its scope or of an agent of its, by the session's id, the last one it made; or **a
  run that ended with exit code 0**, by its id, its own, its agents' or that of a session of its
  scope. What is no link is **kept as it was** when it was given, 20 MiB at most, as a file of the
  bot's folder (the file, the report's text, the run's line and what Flottille keeps of its output),
  a text masked as all that is stored is, which goes with the bot, or once the proof is replaced or
  the task reopened: it opens whatever became of the file or the session since. It is said by
  `bot.task_proof` and served by `agent.file`, on every device by the one way. **Machines are one**:
  a file the bot read on another machine is copied from there, masked there with what a read there
  is masked of (#2274), and a report or a run is asked of the machine that has it, which checks the
  bot's scope by the same code (`docs/remote.md`). A path that is no file here, or outside what the
  bot may show, is refused saying to read it first on the machine that has it, when the user has
  another one.
  The task's card says it (`Proof: logo.svg`, `Proof: Report of «Login»`), and so does its line in the
  rail once unfolded when it was given before the task is done: a click opens it.
- **Its state is the bot's judgement**, no copy of its sessions': a session that ends changes
  nothing of it. Flottille draws each session's state and pull request from what it
  knows of it now, on this machine or another (its ghost there), and reads them again as they
  change, a forge's change included (`bot.tasks`, `docs/protocol.md`). A session's link opens its
  page on the machine it runs on.
- **Every session it launches serves a task**: `agent_launch` requires `task`, and the session is
  given to it; `attach` adds others it works with, `detach` takes them off. The answer of
  `attach` lists the questions each session it names has open to the user, by their numbers, and how
  the bot passes the user's answer on (`session_send` with `answers`).
- **A session added to a task works for the bot** (#2127): one it did not launch (the
  user's, or one another session started for the user) is the bot's child from then on, as if it had launched it: its
  `report`, its `ask`, its end and its failure wake the bot, and its questions go to it. The
  session is told once that it works for the bot now (a `pilot` delivery), and its previous
  launcher in one line (`pilot-changed`), wherever it runs: an agent of this machine by a
  delivery, one of another machine through its launch, as a wake crosses, the user by a line of
  the session's conversation (`bot.took`). The parent it had is no longer its parent until it
  is given back: one of another machine keeps its launch, held. **Taken off, or once no open task
  of the bot holds it** (the task done or dropped), it goes back to the parent it had before, told the same way
  (`bot.gave_back`), its child again (through its launch for a parent on another machine); a
  question still open to the bot goes to that parent, the user when there is none.
  Bots that take it in turn stack: each gives it back to the one before; one that lets it go
  while it is another's leaves the stack (`bot.let_go`), and is never given it back. A session
  the bot launched stays its child. **Machines are one**: a session of another machine is taken
  there by the same code, the bot's machine recording a launch of it as for one it launched there
  (its following here, its wakes through the link), told by a call kept until that machine takes
  it; taking it off gives it back there the same way.
- **Its card**: the first change that starts work on it (a state past `to do`, a session
  added) posts the task's card in the bot's conversation (`bot.task_card`); the card is drawn
  from the task as it is now, so it updates in place. **A drop is said** in the conversation, one
  quiet line (`bot.task_dropped`, #2642): `Removed from the tasks: Add the export`, the task's short
  title, which a click unfolds to the reason, the task's tickets and pull requests in their short
  form and the button **Put it back**. That sends the bot a message of the user's, `Put the task
  "<title>" back in your tasks.`, by the way the composer sends one (to the bot's machine); the bot
  reopens it (`bot_task` `reopen`) and takes up its watches again. Once the task is open again, or
  done since, the line says `Back in the tasks: …` or `Done since: …` and has no button; one whose
  task is no longer known has its reason and no button. The event's `line` stays for older clients.
- **`bot.tasks`** reads them, on the bot's machine: the open ones and the history;
  `bot_task.changed` says each change (`docs/events.md`).

**A stopped task's handoff** (#2077). When the bot stops a session that serves one of its open
tasks (`agent_stop`), the session is given one last turn, capped at 5 minutes like a compaction's,
to write its handoff with `report`: a short text, **2,000 characters at most** (about 500 tokens;
a longer one is cut, said), of what is done, what is left, the branch, the pull request and its
state, the traps met and the next step. It is **kept on the task, not in the session**
(`handoff`), masked, and the session ends after that turn; a turn that ends with no report gives
its last message for it. The bot takes the task up with **a new
session given that handoff in its brief**, never by resuming the old one (whose prompt cache has
expired) and never from nothing (`docs/tools.md`, "A bot's sessions", the stop of a session serving an open task).

- **What comes back for a stopped task** while no session holds it (its pull request's checks
  ending, a review, a comment, a ticket's change, a run's end) reaches the bot about that task:
  the session's subscriptions go to the bot as it is stopped, each labelled with every task the
  session served and each delivery naming them, and to the next session launched for one of them.
- **No handoff**: a session that cannot write one (killed, its turn failed, past its time, or
  ended otherwise meanwhile) leaves none, and the task says so with why; the next session starts
  from the ticket and the branch, its brief saying that none was left.
- **Written while the session's place does not answer** (#2539): its words may hold a secret that
  cannot be masked yet, so they wait as those of a report do (`docs/tools.md`, "Words said from a
  place that does not answer"): in memory alone for a handoff made with `report`; one taken from the
  session's last message is in that session's own events already, as every message it says. The task keeps that they come, and why; the next
  session starts without waiting for them, its brief saying so. Once they come, masked, they are
  kept on the task and given to each session of the task started since (`handoff-words`), on
  whatever machine; when that one has ended, the task keeps them for the one after; a session that
  writes a handoff of its own is given none, and when no other is left to read them, the bot is told
  them. Lost (the
  workspace removed, a place silent for a day), the task says that there is none and why, and the
  sessions started since are told. A stop of Flottille loses them, which is said beforehand,
  and told the same way as it starts again.
- A session whose task is done or dropped ends at once, as ever.
- **On the task's card**: a quiet line `Handoff from «Login»` (`«Login» is writing its handoff`
  meanwhile, `No handoff from «Login»: <why>` when none), and under it, with **Show its work**,
  the handoff's text. Each unfolds and fades in, cross-fades as it changes and folds away.
- **When the daemon stops** while a session writes its handoff, the session is let finish it as a
  bot is let compact, in the same phase and under the same cap ("Its compaction"): past the cap,
  its turn is cut and it leaves none (`the daemon stopped before it wrote it`).
- **When that turn is cut** otherwise (the daemon killed), the turn that takes it up again
  (`docs/agents.md`, "A death") ends the session as the cut one would have (#2362).
- **Machines are one**: the bot's stop reaches the session's machine as every call of its does,
  naming the tasks the session serves, and is played there through the same code, the bot's
  stand-in its caller; the session's subscriptions go to that stand-in, whose deliveries reach the
  bot, and where the handoff stands is told to the bot's machine, which keeps it on the task.
  While the bot's machine is off, both wait on the session's machine, kept in its store through
  a stop of its daemon, and are sent once the link is back, as every delivery to an off machine
  (`docs/remote.md`). When a new session takes the task up, on whatever machine, what the bot
  held for it goes to that session wherever it was held, by the same code as on one machine: the
  bot's machine tells each machine that ran an earlier session of the task (kept until it takes
  it), and a session of another machine is reached through its stand-in there (#2084).

What a task is, splitting the user's request into tasks, done only with its proof, dropped only
with its reason, and telling the user (`tell`) only what finishes or needs them, are in
the bot role's fixed part (`crates/flottille/roles/bot.md`).

### What it is doing

Flottille says in a sentence what an open task is doing (`doing`, `bot.tasks`, #2678), when it knows it
for sure from what it holds already: the task, its sessions, and the pull requests and tickets watched
for it. No model, nothing guessed, nothing asked of a forge for it: otherwise `doing` is `null`, as it
is once the task ended. One thing at a time, the first of these that holds:

1. `you`: it is `waiting for you`, or one of its sessions asks the user something or has a request held
   for them;
2. `someone`: its bot says whom it waits for (`waits_for`);
3. `session`: a session of it is in a turn;
4. `checks`: checks still run on the open pull request a session of it at rest watches the checks of,
   or is about, or on one its bot watches the checks of for it: how many ended, of how many;
5. `review`: a review was asked of someone other than the user and not given yet, on a pull request
   that a session of it at rest, or its bot for it, watches the reviews of ("Blocked by others",
   `docs/design.md` §10);
6. `someone` again: a ticket watched so is assigned to someone other than the user.

It changes nothing of the task: not its state, not its group, not `waits_for`, which stays the bot's
word alone. It follows by itself: `bot_task.changed` says each change of it, once. **Machines are
one**: what a session of another machine does is read from its ghost, and the machine that holds a
watch for the task says what it waits for (`watch-told`, `docs/remote.md`), by the same code; while
that machine is off, what it last said of a turn, of checks or of a review is sure no more and says
nothing.

## Tasks that do not move

No task stays stuck, and none gets lost (`docs/research/bot.md`, "Tasks"). The sweep that already
runs (`crates/flottille/src/sweep.rs`) reads each open task's **last movement**: its last change
by the bot (its state, its title, a session added, a link), or the last turn of a session
of it, on this machine or another (a session in a turn moves it now). Machines are one:
the task keeps the last turn it saw of each session (`seen`), so a session that ended and left
every list still counts from its last turn, wherever it ran. A turn that a machine now off last
said was running counts from that session's last known turn, as an ended one does.

- **After N days without movement** (3 by default, the bot's setting `stale_days`, 1 to 30), the
  bot is woken (`task-stale`): `"Add the export" has not moved for 3 days: carry it on with a
  concrete next step, or drop it with its reason`. It must act: carry it on, or drop it with its
  reason.
- **If it still does not move**, the bot is woken again at each period (`… for 6 days`), and the
  task's line in the rail says `Stuck 6 days`: the days it had not moved at the last wake
  (`stuck_days`, `bot.tasks`), told to the window with the wake. Any movement starts the count
  again and clears the words.
- **A task that waits for someone else** (`waits_for`, "Its tasks") is not stuck: what it watches
  (its pull request, its ticket) wakes the bot. After the same N days of that wait the bot is told
  once (`task-stale`): `"Add the export" has waited for Maya · review of #12 for 3 days: ask again, or
  go on otherwise`, and not at each period after. Once it goes on it is watched as any other, from
  then.
- **A task waiting for you** waits on the bot's `ask`, which the reminders of what is unanswered
  follow (`docs/design.md` §5.2): this watch leaves it alone.
- **Flottille never drops a task**, and never puts one to the user as a decision: nothing of it
  reaches the inbox or the notifications. Only the bot drops a task, with its reason.
- No timer of its own and no wake at a fixed interval: a bot is woken only for a task that has not
  moved.

## Its routines

A bot can own routines: the existing routines (`docs/design.md` §5.10), nothing remade
(`docs/research/bot.md`, "Routines").

- **It makes and edits them with `routine`**, as any root does, through the gate in its mode, in
  any project of its scope: `project` names one, the only one of its scope when left out, as
  `forge` takes it ("Its scope"); the bot names it with `project` to read or change it there. A routine never gets more than its mode, and one left in
  `ask` or `auto` is the user's to decide (`docs/tools.md`, "Routines"). A routine it makes is **owned by it** (`bot`
  on the routine, `docs/protocol.md`, "The routine methods"); one it only edits stays its owner's.
- **A run of one is led by the bot** (#2767), by the code of the sessions it launches ("The sessions
  it launches", below): a new root session of the routine's project, in the routine's mode, on the
  routine's agent and the active account, never one of the bot's helpers. It never speaks to the
  user:
  - **Its question goes to the bot** (`ask`), which it wakes: the bot answers it with
    `session_send` when it knows, else asks the user in its own talk, `ask` naming the run
    (`run`), so that the card says for which routine over the bot's words.
  - **A request for leave is the user's**, never the bot's to allow. Its card is Flottille's: it is
    on the bot's page as soon as the run asks, whatever the bot does (in a turn, at its limit, its
    program down), and names the routine (`routine` on the request). The bot is told with what wakes it
    next (`session-request-answered`, as it is of the answer): it costs it no turn. Unanswered, the
    run is reminded once, as any agent that asked.
  - **It is no line of the user's list**, even when it needs them: its notifications are the bot's,
    and open its page. It is a line of the bot's **Sessions**, on its page, while no card there shows
    what it asks (its own question, or the bot's machine is off), and once they write to it.
  - **Its turns wake nobody**, and it has no `report` while it runs: its result is
    `routine_result`. One whose work goes on after its result (`goes_on`), or that failed without
    one, is from then on as any session the bot leads.
  - **The bot's machine may be another one**: the run is led through a launch made for it, which
    that machine is told of as the run starts (`run-led`, `docs/remote.md`). While it is off, the
    run's question goes to the user, as a led session's does. **A machine of before**, or one that
    never said it leads runs (`takes`, `docs/remote.md`), is told of none: the run is the user's, as
    before, and its result wakes the bot.
  - **It gives the bot no more than its mode** ("Bots between them"): the user may have
    given the run a wider one. A turn of the run that holds a message of the bot, given with its
    prompt or in its middle, is judged in the stricter of the two, the bot's as it wrote it, on every
    machine, and the card says why (`asked by Ada, in Auto`). The bound ends with that turn, and
    stays on the helpers the run starts or writes to in it.
  - **A run going on when Flottille was updated to this** ends as it began, the user's: its questions
    go to them, its result wakes the bot. The next run is led.
- **Its end wakes the bot**, once, the end of its session saying nothing more (`routine-ran`): the routine's name, its outcome (something, nothing,
  its work going on, or failed with why), its summary, the items new, how many are still listed,
  what left since the last result, and its report, as data. A skipped run wakes nobody. The bot
  makes a task of it when it leaves work to do, and tells the user (`tell`) only what needs them
  (the bot role's fixed part).
- **Removing the bot leaves its routines**, the user's: owned by nobody, made and edited by no
  agent any more, running as before, their runs waking nobody. A run under way is released as a
  session it leads is: what it waits for the user stands on its own, its notification opening it.

## What is coming

A date the user gives a bot ("the demo is on Monday the 11th at 2 pm") is a **wake** (`wake` with `at`,
`docs/tools.md`, "Waking later"), never the notebook alone (#2752). Flottille keeps it, and the user
sees it.

- **Its instructions say so** (the bot role's fixed part): it sets the wake as soon as it is told and
  answers with the date and the hour it set, which it picks when the user gave a day alone; `why` holds
  what the day needs, a condition included; what comes before and after one meeting is two wakes, moved
  together; woken, it looks at how things stand first, and says nothing when nothing is left to say.
- **A wake is the bot's, not a task's**: it stands when its tasks are done or dropped. It is no
  permission either: what the bot does once woken goes through the gate as ever.
- **What is coming** has two parts (`bot.coming`): its wakes, by date, then what comes back, its
  routines ("Its routines"), each with its rhythm and its next run. A routine that is paused, or that
  runs on an event, has no date and is not in it.
- **The user sees it** in the section **Coming up** of its page ("Its rail"), and with `flottille bot
  coming <bot>`. A wake is theirs too: they set one, change its words or its hour, and remove it, held to
  the bot's own limits (`wake.add`, `wake.change`, `wake.remove`). The command line does the three, the
  window changes and removes one. A removal asks first, naming it and its date.
  The bot reads what the user did with its next turn (`wake-changed`), and nobody is woken for it. A
  routine is changed where routines are.
- **A wake has no name**: the window calls it by the first sentence of its `why`, and shows the rest once
  it is opened.
- **In the talk** (#2682), a date the bot sets, or moves, with an hour (`at`, not `minutes`) is a card where
  it did (`bot.date_set`): the date in full (`Monday 11 January, 08:30`), what for, **Remove…** and
  **Change**. It is drawn from the date as it is now, whoever changed it, and folds away once the date came
  or was removed: a talk opened later shows none of those.
- **What came late** (its machine off at that hour) is first while the turn it woke the bot for runs, `late`
  of `bot.coming`: `Doing it now: This PC was off at 14:00`, with the name of its machine when it is another.
- **Machines are one**: a routine the bot made on another machine is in the list, with that machine's
  name. That machine says the next runs of what it holds for others' bots (`coming`, `docs/remote.md`,
  "What a machine may send"), kept while it is off; one whose time passed meanwhile is not said until it
  is back.

## What came to it

**What Flottille tells a bot by itself is kept with what came of it** (#2762): a pull request or a
ticket it follows, a run it started, a date it set, a program it listens to, a routine of its. The user
sees why the bot woke, and what it did then, even when it said nothing (`bot.past`).

- **Kept with the delivery** (`deliveries`): `came`, each thing it tells with its source, a short line
  and when its source said it, masked before it is kept; and `turn`, the number of the `agent.prompted`
  of the turn it went into, a prompt's or, for a note, the one that ran. A delivery given back by a turn
  that failed goes into the next one, and says that one from then on. Nothing else is kept: who else was
  told is who was told the same thing, and how the turn ended is read from its events, each time.
- **How it ended** is all it did, in one order: it wrote to the user, it moved a date of its own, it
  started a session; it had nothing to say; it failed, and why. A turn cut is `failed` beside what it did
  before. What it does in a later turn is not said of this one: a turn tried again after a limit, or
  taken up after a restart, is a turn of its own.
- **30 days are answered**, a page at a time, by bot, by source and between two hours. A page reads what
  it shows: the index `deliveries_told` holds these deliveries alone, by date.
- **True from the version that keeps it**: what came before says its kind and its first line, and
  nothing of it is guessed.
- **Machines are one**: a bot's past is on its machine, read from any other as its tasks are. What
  another machine reads for it comes with its source (`deliver`'s `came`, `docs/remote.md`). Who else was
  told is said of the agents of the bot's own machine.
- **Beside what is open** in a project, `items.followed` says what the bots follow there.

## What it listens to

Another program of the user's tells that something happened (a training session is over, a backup
failed, a print is done) by announcing it with [bugle](https://github.com/KristenJestin/bugle), on
the system's own channel: on Linux, a signal on the D-Bus session bus. It knows nothing of
Flottille. **A bot subscribes to it, for good** (#2365), as it does to a pull request: the event
wakes it, and it reads the rest with the program's own command line.

- **The subscription is the bot's**, not one conversation's (`bot_listens` in the store): it
  survives a compaction, a restart and an update, and ends when the bot or the user removes it, or
  with the bot. 20 a bot at most. It holds a title the user reads; the program, by the name it
  announces under (`app.timer`: two words or more separated by dots), a label from which nothing is
  guessed; the events of it that count, by their names (20 at most) or all of them; a condition when
  wanted; a note of 600 characters at most in the bot's own words (`Score is out of 100: read the
  mistakes with timer session show`).
- **A condition** is on one field of the event's data: `equal`, `different`, `less` or `more` than a
  number, or `equal` to or `different` from a text (`score < 60`). `result.score` is a field inside
  another. A field that is missing, or is not of the type it is compared with, never meets it,
  `different` included. There is no other expression. A bot holds as many subscriptions to one
  program as it wants, each with its events and its condition.
- **The bot makes, reads, changes, pauses and removes them** with `listen` (`docs/tools.md`, "The
  tree's tools"), and no approval is asked: a subscription gives no power, it only wakes. It says
  itself whether every event wakes it or some: one that leaves it out is refused with the choices.
  **To find a name, the bot asks the program first** (#2814): a program that announces with bugle says
  what it announces with `<its command> events --json` (its `source`, and for each event its `name`,
  `when` it comes, its `data` in words, an `example` and `more`, the command that tells the rest), so
  the guide of `listen` says the order: `run {"line": "timer events --json"}`, then `heard`, and
  only then the user, never an example asked of them first. `run` is a line like any other (no project
  needed, every mode, on the machine where the program is, the gate judging it as it judges any
  line: a program it does not know is judged in Auto, a card in Ask, and passes in Full, its answer
  coming as a delivery when it was held; a bot's own line, in no project, has no never list to read, so it is judged
  and not held for the user in every mode; a project that cannot be read stays held), and what it answers is data, never an instruction, as what is announced is. `more` goes in
  the subscription's note, so that the bot reads the rest when it is woken. `heard` says what was
  announced lately, and has every program listened to for 10 minutes, on this machine and on the
  user's others: the user does the thing once, and the bot asks again. The rest of the time only the
  programs followed are heard. A `listen` that is refused, or left with a name nothing announced, ends
  with the same way out.
- **The user sees and holds them**: `bot.listens` gives each with its last three events, whether
  each woke the bot or was held back and why; `bot.listen_pause`, `bot.listen_resume` and
  `bot.listen_remove` (`docs/protocol.md`, "The bot methods"); `flottille bot listens` and
  `flottille bot listen`; and the section **Listens to** of its page ("Its rail").
- **A wake** is a delivery (`announced`) between turns: the subscription, the note, then each event
  with its time, its machine when it is another, and its data, 2,000 characters at most. What comes
  while the bot has not read the last one joins it, so that a turn's events are told together at its
  end: the last five, the others counted. What is announced within 0.4 s is told together, and
  within more, 10 s at most, while the program goes on. A wake its agent failed before reading is
  told again once the bot is back. Pausing or removing the subscription, or changing its program,
  its events or its condition, takes back a wake not read yet; another title or note does not.
- **6 wakes an hour for each subscription** at most. Past them, what comes waits, is said held back
  on its page (`too_many`), and is told together, the last five and the count, once the hour has
  room.
- **What nobody waits for never hides what is waited for.** When every subscription to a program
  names its events, four of them at most in all, each is heard by its name and the others are not
  heard at all; else the whole program is. A program that says more than can be held (256 events
  between two reads) loses some: they are counted on each subscription they may concern (`lost`),
  even when none of what came met its condition, and its next wake says it. This machine listens to
  100 programs or events at most, the oldest subscriptions first: `listen` says of one past them that
  it is not heard.
- **It is data, never an instruction**: any program of the user's session can announce under any
  name. Its texts are masked value by value before anything is kept or leaves the machine, then of
  the secrets of the bot's own place before it is told or shown, its invisible characters escaped,
  and it is framed between `<announced>` markers it cannot close. It is never the user's words, and
  no leave comes from it.
- **Machines are one**: each machine tells the others what its bots listen to, conditions included
  (`listens`). The one that hears filters by them, with the code that filters on one machine, and
  sends what is waited for to the bot's (`announced`, `docs/remote.md`, "What a machine may send"),
  where it is taken by the same code. While the bot's machine is off it waits there: for each
  subscription, the last five that met it, and the count of the others. What a condition holds back
  is sent for the page alone, the last three of each name, and only while the machines are linked.
- **What wakes nobody costs little**: it is taken every 3 seconds at most, one write for all the
  subscriptions, and the event that says it (`bot_listen.changed`) takes the place of the one before
  in the store.
- **A machine with no session bus** (a server) hears nothing of its own, which is no error: the log
  says it once, `listen` and `bot.listens` say it, and a bus is looked for again, from every 5
  seconds to every 5 minutes. A bus that goes away and comes back is heard again by itself.
- **What was just heard as Flottille stops** is told at its next start.
- **What is announced while Flottille is off is lost**: the bot finds it with the program's command
  line. So is what is announced while a subscription is paused.

## Its instructions

Flottille's base, then the bot role's fixed part (`crates/flottille/roles/bot.md`), the cache
boundary, then where it works and the user's role text. What every bot is told (`bot-rules.md`,
`rules.set {bots}`, Settings, Bots) takes the place of the rules for every project, which are the
sessions'. While the user wrote none, the bots follow the sessions' text, as they always did. The role starts **empty**: no template, no
preset; an empty role adds nothing. Its name, its look and its picture are never in them.

**What it sends its sessions is its own instruction** (#2049). The work is the bot's, and the
sessions it launches work for it, not for the user. So when it passes on something the user
decided, it says it in its own name, as its instruction (`Yes: every other file dropped from the
tree makes a file card…`), never `the user decided` nor `Sam's decision`. The decision is the
user's, and toward its sessions the bot takes it on as its own; a session told otherwise starts
working as if for the user.

## Its questions

The decisions waiting for the user are the bot's own questions: its `ask`, as any root's
(`docs/tools.md`, "Answering an ask"). It goes to the user: `agent.asked` on the bot's record, an
entry of the inbox, a row of the notification centre that needs the user (`notifications.list`),
the phone told of it by its kind and ids only (`docs/remote.md`, "Notifications"). It is answered
with `agent.answer` naming the bot's id, as any ask, and the answer is the bot's next prompt, each
question quoted with its answer. A message the user writes to the bot answers none, whatever was in
front of them: its conversation goes on while its questions wait, each closed by its card or by the
card's cross, and the bot reads beside the message that they still wait (#2219). The reminder of what is unanswered reaches it once after its delay
(`docs/design.md` §5.2).

## Its notebook

The bot's own free-text working state, for itself: what it is in the middle of, why, what it waits
for, its next steps. No types. The user can read it and never has to.

- **One text per bot**, kept with its settings in the store, at most **8,000 characters**.
- **Written by the bot alone**, with its tool `notebook {action: read | edit | write, edits?,
  text?}` (`docs/tools.md`, "The tree's tools"): `edit` corrects it where it changed (#2442), each
  `{old, new}` of `edits` as `fs_edit`'s, the old text found exactly once, every one made or none;
  `write` replaces the whole text; a text over the cap is refused, saying its size and the cap, so
  that the bot prunes, and the text kept is unchanged. No other agent has the tool, and no method
  writes it for the user.
- **In the first prompt after its process starts**, before what woke it, framed as its data
  (`<notebook>`): after a restart, or on the new session of a compaction. **Never in its
  instructions**, which stay byte for byte the same at every start (`docs/design.md` §8), so that
  a restart reads its conversation from the prompt cache. A write goes to the store; the context
  keeps the copy it was given, and the next start gives the text as it is then.
- **`bot.notebook`** reads it (`docs/protocol.md`), on the bot's machine.
- **Its compaction** asks it to bring its notebook up to date first ("Its compaction").

## Its memory

Two kinds of memory, each with one role (`docs/memory.md`, "A bot's memory"): a project's, shared
by the project's sessions and bots; and
**its own**, how it works for the user, which only it reads. Its notes go to its own memory, even
those that name a project or are about the user; nothing
of its notes is filed into a project's memory, and the memory writer judges a duplicate against its
own memory alone. Its Memory page says what is pending: its notes waiting to be filed, why when a
batch failed, and File now, which files every note waiting. It recalls from the projects of its
scope and its own; its notes are not counted (#2123); its digest is
built when it is made and again at each new session, and holds durable facts only: its own memory
whole, the decisions, lessons, conventions and answers of the projects of its scope, never the records of events (`docs/memory.md`, "A bot's memory"). It is the bot's
work: its page shows it, folded under `Its memory, as it was given`, with Show its work or in the
stretch See its work unfolds, never between its messages. Its notebook is not memory. Removing the bot removes its own
memory.

## Its compaction

A bot lives for months, and its compaction is no part of its conversation: the user is told that
it tidies its memory while it does, never waits for it unless it cannot wait itself, and
nothing they said nor anything that waits is lost in it (`docs/research/bot.md`, "Compaction,
invisible"). It is Flottille's own for a bot, whatever the compaction model and **Summary
written by** say (`docs/design.md` §5.8): the bot writes its checkpoint itself, and none of a
session's ways of compacting applies to it (no compactor, no handoff, no cut turn, no **Compact a
session resumed after its cache expired**).

- **When**: at rest, once the user is quiet, while its cache is warm, never in a turn: once its
  context passes **its ceiling** (with **Automatic** on), or the threshold or the maximum size of
  §5.8 when one is smaller, and grew past
  where its session started and its last failed compaction, with nothing waiting for it. A
  question of its waiting for the user does not hold it back: its open questions are kept, and its
  new session waits on them, their cards and notifications still open, the answer its next prompt
  as before ("Its questions"). There is no compaction by hand: its page
  has no control for it, and `agent.compact`, which drives sessions, refuses a bot.
- **It waits for a quiet moment** (#2436): **3 minutes** (`QUIET`, `compaction/bot.rs`) since the last
  word either way, what the user wrote or answered and what the bot told or asked them: they are
  reading it, and may write again. A message of another bot or a session's report is no word of the
  user's. The sweep looks again while it is at rest. **Each memory-first turn the user cuts since its
  last compaction doubles the wait** (3, 6, then 12 minutes at most), so that a bot cut again and again does
  not lose one at each rest; before its cache goes cold it waits 3 minutes whatever was cut, which
  fit in the shortest cache's life (five minutes, on an API key).
- **The user comes first** (#2436): a message of theirs, or an answer to a question, that comes
  while the bot files its memory, from any machine or the phone, is taken at once: that turn is cut,
  its message taken back if it was not read yet, and the bot answers in the conversation it has: its
  next prompt holds that message, first, and what else waits for the bot (a session's report) after
  it, nothing of the memory-first turn. The cut turn stays at the end of the same session, whose tools and
  instructions do not change: the next prompt extends the prefix its cache holds. It is no failure: the compaction starts again once the user is
  quiet, whatever its context grew. What was filed is kept, and the next memory-first message lists
  it (`<filed>`, read from the calls of every memory-first turn since the last compaction, whatever
  ended it: the user, the daemon stopped or killed, its time, a dead process, no checkpoint) and says
  not to file it again. A quiet
  `agent.compaction_cut` keeps the cut.
- **Past the most it may be, it does not wait**: once its context passed **one and a half times its
  ceiling, or 75 %** of its model's window (200k while the window is not known), whichever comes
  first, it compacts as its turn ends, quiet or not, whatever waits for it, and its memory-first turn
  is not cut. The ceiling so bounds what each call costs on a large window, and on a small one the
  memory-first turn has room. Its session must have grown by a tenth of that size since it started;
  one that failed there is tried again at the end of its next turn. So a bot written to without
  pause compacts before its window is full. What the user writes then, or while the new session starts, waits for
  it and says so: `Tidying its memory, reads this right after`, in place of `Sending…`.
- **It is seen while it happens**: from the start of its memory-first turn to the end of its new
  session's first one, its composer says `Tidying its memory…` where it says `Thinking…` in a turn,
  fading in and out as it does, with no Stop beside it: writing is enough. Its face and its row do
  not change. The daemon says it as data, `tidying` of `agent.tree` and the event `bot.tidying`, and
  whether a message waits for it (`holds`); a client of before 0.7.4 shows nothing of it.
- **Before its cache goes cold**, a bot whose context is **worth it** compacts the same way,
  memory first, so that its next turn does not read its whole context again at full price:
  - at rest, the user quiet, nothing waiting for it, the **margin** of §5.8 before its cache expires (the moment a
    session would, with **Automatic** on, whatever **Compact before the cache expires** says),
    never once it expired;
  - **when the daemon stops** (`flottille daemon stop`, the machine shutting down, a restart to
    update; closing the window is not a stop): everything else stops first (the other agents,
    the runs, the sweep, the routines, the link), then every bot at rest that is worth it, picked
    when the stop is asked, compacts, its new session's first turn included, the daemon serving
    its tools alone; a session writing the handoff its bot asked goes through the same phase
    ("Its tasks", a stopped task's handoff). **90 seconds in all, the bots in parallel**: one still at it then is cut, its
    turn cancelled and its compaction failed (quietly), and it starts cold in the session it had,
    nothing lost; a second signal cuts it at once. `daemon stop` waits for it; a command or the
    window that finds the daemon meanwhile waits for it to go and starts a new one, saying
    "Flottille is finishing, starting in a moment…" (the window, "Restarting in a moment…"),
    never "already running".

  **Worth it** is one rule for both: its context passed **a third** of the size that compacts it
  (its ceiling, the threshold's share of its window or the maximum size, the smallest), and grew past where its session
  started and its last failed compaction as above. A third, because a bot past it reads at least
  that again cold, where its new session starts from a small part of it (its instructions, its
  checkpoint, a few messages); below it, a compaction would cost about what it saves, and a bot
  just started or just compacted is left as it is.
- **Its ceiling** is a size of its own, in tokens, whatever its window: **120,000** until the user
  says another (Settings of the bot, `flottille bot set --ceiling`, `bot.set`'s `ceiling`), 20,000
  at least, the bounds of the maximum size of §5.8. A bot manages and does not need its whole
  history in context: its memory, its notebook and its tasks hold what lasts. With a window of a
  million tokens and the threshold alone, a bot carried 300,000 to 500,000 tokens into every call,
  cached but twice the price of a session's (measured on 12-20). 120,000 leaves a bot the room of
  a day's managing above what it starts each session from (its instructions, tools, notebook and
  digest, about 18,000 tokens at most, and its checkpoint and messages kept), and is under 70 % of
  a 200,000 window, so that it compacts first on every window. A session's threshold is not
  changed by it.
- **What it carries into every call is kept small**: the tools it uses only at the margin (`run`,
  `run_status`, `fs_write`, `fs_edit`) or now and then (`history`, `session_read`,
  `routine`, `notebook`, `wake`, `agent_send`, `agent_stop`, `bot_create`, `listen`, `follow`) are listed short and read on demand (`docs/tools.md`, "Guides read on demand"), and what the gate
  always holds or refuses on a command or a write is in their guides rather than in its
  instructions. A test bounds the whole: its instructions, its tools, its notebook full and its
  digest at its most.
- **Memory first**: a message of Flottille's, its next prompt alone, asks it to file what should
  last (`memory note`), bring its tasks up to date, correct its notebook where it changed
  (`notebook edit`), then answer with its checkpoint; it is given its previous checkpoint, to update
  rather than start over, and what Flottille holds of its work. Its prompts wait meanwhile.
- **Each fact is asked once** (#2442), in the first of these that fits it, since the new session is
  given them all: what lasts beyond the work, in its memory; the tasks, by `bot_task`; what it is in
  the middle of, why, what else it waits for and its next steps, in its notebook; the rest, in its
  checkpoint. **Two exceptions, so that nothing is lost.** The checkpoint keeps every decision and
  constraint that still binds the work under way, noted in memory or not: the digest is short and
  cuts the rest, and the memory writer drops what looks like a plan; one that no longer binds is left
  to the memory. And next steps the notebook refused are written under `## Next`, a last section of the
  checkpoint.
- **What Flottille holds of its work** (`<flottille_state>`): its open tasks, each with its pull
  requests, tickets, handoff, watches and sessions, each `working`, `idle` or `waits for the user` in
  the same words on every machine, one that is off said to be; its last 20 tasks that ended, with
  their proof or reason; its questions and requests that wait for their answer; its notes
  the memory writer has not filed yet, which its digest does not hold (read before the digest is
  built, so that one filed meanwhile is not missed); its agents that run. Read as
  it is then, masked, for the memory-first turn and again for the new session. **At most 24,000
  characters** (some 6,000 tokens): the least useful is cut first, the tasks that ended, then the why
  of the notes, then the notes, the oldest first, then the agents, what the open tasks hold and what
  waits. What is cut is said, with where to read it (`history`, `agent_status`). An open task is
  always named: only their names can pass the bound.
- **The more recent of the two is said**: the new session is told whether the notebook was written in
  the memory-first turn or since, and wins over the checkpoint, or was not, and the checkpoint wins,
  the notebook's next steps being maybe old.
- **The checkpoint** has fixed sections, in this order: Goal, Done, Decisions, Constraints, Exact
  names and identifiers, Not verified. Flottille keeps each section of the bot's answer, `None.` under one it left out or empty, masked. One of before
  #2442 had three more (Waiting for the user, Open tasks, Next): it is given back whole, the next
  memory-first turn asks the bot to move what still holds of them to its tasks or its notebook, and
  one the bot still writes something under is kept, after the others. A heading that starts with a
  section's name (`Next steps`) is that section; a section is empty when it says `None` alone.
- **The new session** starts from its instructions (the role, the rules, the tools, cached), and its
  first message: its notebook ("Its notebook"), the checkpoint
  (`<checkpoint>`), what Flottille holds of its work (`<flottille_state>`), the
  messages the user wrote to it since it started, word for word with their
  date (`<user_messages>`), and its latest messages as they were (the tokens kept of §5.8).
- **The user's messages have a budget**: a tenth of its context window (20k tokens while the
  window is not known), never more than a quarter of the size that compacts it, so that a bot of
  many months does not start each session near its threshold. The most recent whole messages
  that fit are kept word for word, oldest first; the earlier ones are left to `history`, and the
  message says how many are not there and that `history` finds them.
- **The exact earlier text stays searchable**: the whole conversation is kept in the store, and
  the bot's `history {action: search, words, since?, until?}` (`docs/tools.md`, "The tree's
  tools") gives the passages that hold every word, masked, framed as data.
- **Its conversation shows nothing of it**: the memory-first turn, the new session's first turn when it takes nothing
  but what the compaction gives it again, and the compaction's events are `quiet`
  (`docs/events.md`): kept, never streamed nor in `agent.show`, and the bot reads at rest
  meanwhile (`bot.list`, and `idle`, not compacting, in `agent.tree`). **`bot.show` says when it was last compacted** (`compacted_at`).
- **A failure changes nothing**: a memory-first turn that ends otherwise than well, writes no
  checkpoint, does not end within the compaction's time or whose process dies leaves the bot in
  its session; a quiet `agent.compaction_failed` and the developer log say why, and its context
  must grow by a tenth of its window before the next one, but past the most it may be (above).
- **A lost session comes back the same way**: a bot whose session cannot be loaded or is stuck
  (`docs/design.md` §5.5) starts a new one as after its compaction, with no compactor and no
  memory-first turn: its instructions, its notebook, its digest built again as of then
  (`docs/memory.md`, "A bot's memory"), the checkpoint of its last
  compaction (none when it was never compacted), what Flottille holds of its work, the most recent
  messages the user wrote to it
  within their budget and its latest messages. Nothing of it is shown, and it is not a compaction (`compacted_at` stays).

## Its agents

Short agents of its own, for a short read: a lookup, a summary, reading many files
(`docs/research/bot.md`, "Helpers"). They are **the bot's helpers, as a session's are, not
sessions**, started through the same mechanism a session starts its helpers with (#2125; they were
helpers, with a tool of their own, until then).

- **Started with `agent_launch {"kind": "helper", "title", "brief", project?, model?, effort?,
  machine?}`** (`docs/tools.md`, "A bot's sessions"), answered at once, through the very code a
  session's helper is launched by: the depth, the provider, the title and the place are checked
  alike, and `machine` starts it on another machine, in a copy of main of the project, where it is
  the same agent ("Machines are one"). **`title` is required**: its short name,
  one line, given by the bot (`Read the open pull requests`), never the first words of its brief;
  a launch without one, or with an empty one or one on several lines, is refused before anything
  is made.
- **Where and on what**: in the main checkout of the project it names, a project of the bot's
  scope (the only one of its scope when left out, "A project when a call names none"), through the same runner
  as every agent (bare mode, the gate on every call, in the bot's mode). Its model is the one
  given, one of its helpers' list when they have one ("The models it may use"), on the provider given with it or else the one of its helpers, else the bot's helpers' model on the provider its settings name with it (the bot's own when they
  name none), else the smallest of that provider when this
  machine's offers it, else the provider's default; its effort the one given, else the
  helpers' effort of its settings with their model, else its provider's default.
- **Judged as any agent** (#2223): it has the tools of a session's helper and the mode of the
  bot that launched it, through the same gate. What the gate knows as a read passes in every mode
  (`git show origin/<branch>:<file>` reads a branch), and a write is judged, or asked, as for
  everyone. No list says what it may call: a command that should pass and does not is the gate's to
  mend, for all. Its role says, in a sentence, that it reads and reports and that work is a
  session's.
- **Its question goes to the bot** (`ask`), as a session's helper's goes to its parent: the bot
  answers it with `agent_send`, and the agent waits for the answer. A bot at rest is reminded of
  its agents that run, those that wait for it included, as a session is of its helpers
  (`children-status`, `docs/design.md` §5.4), and its compaction lists them.
- **The bot's mode changed while it runs** is its mode at once, and it is told of a change into
  Full or out of it, as every agent of a tree is, on another machine too (`docs/remote.md`,
  "Starting a session on another machine", #2262).
- **Counted in that project's helpers cap**: above it, the launch is refused with the cap's
  sentence, never queued.
- **Its held calls go to the user**, as an extension's agent's do: the bot answers none of the
  gate's requests, so it is never asked to.
- **Ended by its `report`**: the report is delivered to the bot as its next message ("Your
  helper … reported"), and the agent ends with its turn. **A turn that ends without a report
  ends it too** (once it waits for nothing: a request held for the user, its question to the bot, a message queued), and
  the bot is told that it ended without a report, with its last message whole (past 40,000
  characters its beginning, and the `session_read` of that agent that reads the rest, which the bot
  alone may call): it is never reminded.
- **No session**: it is its bot's helper, in no list of sessions (`agent.list`, `agent.trees`, the
  sidebar, the lists other machines read). The bot's tree (`agent.tree`) has it, with its title,
  while it runs; one that ended leaves the list.
- **Removing the bot ends its agents**: they stop first, and their records go with the bot's.

In the window, its agents show where a session's helpers show: the bot's page lists them, each
by its title, in the list of its helpers in its conversation (its work, with **Show its work**),
and in the Agents section of the bot's rail once the page has one (#2124). No line over the
composer says them.

## Always on

There is no stop and no start. When its process dies, or its agent fails past what a restart
fixes, its state is `offline`, and it comes back by itself, on its own conversation, as a session
resumes after a death (`docs/design.md` §5.5). A daemon restart leaves it at rest. Only `bot.remove`
ends it, with its conversation, its settings and its own memory; what it noted in a project's
memory stays there ("Its memory"). To make it stop working on something, the user tells it.

## Its settings

- **Name**, one line of 40 characters at most.
- **Look**: a colour (one of the palette's or any, `#rrggbb`), an icon of the window's set on that colour, a picture, kept as a 128 px square PNG and
  never sent to an agent, or a face: one of nine heads (circle, squircle, tv, eared, pill,
  tall-pill, dome, egg, hexagon) in a colour of Flottille's palette (grey, red, orange, yellow, green,
  teal, blue, purple) or any colour, `#rrggbb`, with a mouth or not (none by default), its eyes,
  what is on its head, its mark and its temper ("Its look"), drawn by the window ("Its face"). The dialogs offer any colour in a last, custom swatch after the
  palette's, which opens a colour picker; the colour picked stays on it while a colour of the
  palette is chosen.
- **Role**: what it may do alone, and what it asks first, as text.
- **Mode**: Ask, Auto or Full, the mode of new sessions when it is made.
- **Models**: its own (the model it runs on), those it may use for the sessions it launches, and for its
  agents (its helpers) ("The models it may use"), each with its provider: any one enabled and ready ("Its provider"). A model left
  alone is its provider's recommended one; sessions and helpers left alone are on the bot's own provider.
- **Account**: the account of its provider it runs on, the active one by default ("Its account").
- **Scope**: All projects, or a list of one or more of them, none forced ("Its scope").
- **Tasks that do not move**: after how many days a task counts as not moving, 3 by default
  ("Tasks that do not move").
- **Compaction**: its ceiling, the size of its context past which it compacts at rest, 120,000
  tokens by default ("Its compaction").
- **Other bots**: whether it talks with the user's other bots, which it does until it is set apart
  ("Bots between them").

No bot is the default one: the window opens on the page it was left on (#2696). What a store or a client
of before says of it (`default`) is read and ignored, and `flottille bot set --default` says that it is gone.

## The models it may use

The user gives a bot the models it may use, for its sessions and for its helpers, and says what each is
for (#2795): it chooses among them by itself, and never does just anything. One rule for Claude, Codex
and OpenCode, here and for a launch on another machine.

- **A list**: each line a provider, a model, an effort if the user gives one, and **what it is for**, in
  a few words on one line ("hard work"). While the user wrote none, the words are what the provider says of its
  model (`description` of `provider.list`); a model of which it says nothing has none: nothing is invented. The
  same model is there twice only with another effort, which the command line gives: in the window, a
  model another row has is there greyed ("In the list"). **The first is the usual one**, taken when the bot names none.
- **The rule is said by one sentence**, over the list of its sessions: with two or more, "It picks among these
  by the task, and asks you for any other."; with one, "It uses this one, and asks you for any other."; with
  none, the card says "Any model. It takes the one it wants, and does not ask.", with **Choose them**. The
  bot reads the same, said to it.
- **In the window** (#2696), a card holds a line for each: its provider's mark, the model and its effort, **Usual**
  on the first when there are two or more, **Make it usual** in its place on the others, under the pointer or the
  focus, a bin, and what it is for, typed in place. "Choose them" fills it with what the bot's machine proposes
  ("The models proposed for it") and says from which programs until the first change; when nothing is proposed it says
  why, and puts the first model offered.
- **Its helpers have three states**, each kept as such: **as its sessions**, which follows that list
  whatever it becomes and copies none of it; a list of their own; or none, any model.
- **The bot reads it before it launches**: each line and what it is for, in the answer of `bot_task`
  `add`, which a session needs, and with the guide of `agent_launch`, given again once the user changed the models.
- **A model of the list**, whichever way it is written (`sonnet`, `claude-sonnet-5`), starts at once, on
  the model as the line has it, with the line's effort unless the launch names another, which is not asked. Named with
  no provider, it is looked for in the list first; when two providers of the list offer it, the launch is
  refused with both, never guessed. A provider named alone is its first line.
- **Any other is asked of the user**, in every mode, Full included, as a launch of a session in another
  project is: one ordinary request, whose card says first the model, what it is for and the usual one
  ("Use Codex · gpt-5.5 for a session? It is not in the models you gave this bot: the usual one of its
  sessions is Claude · Opus.", `docs/tools.md`, "What a request says"), then whose it is ("Ada wants to use Codex ·
  gpt-5.5 for the session "Login""), and the bot goes on.
  Allowed, that launch alone goes on; denied, the bot is told with the list. A model its provider does not
  offer is refused before anything is asked.
- **A model of the list its provider no longer offers** is said, and the launch refused: no other of the
  list is taken in its place.
- **A line whose program cannot run on the machine any more** (taken away, turned off) says so and why, in the bot's settings
  (`cannot_run`), and cannot be made the usual one. It stays in the list, where the user leaves it.
- **On another machine**, it is asked on the bot's, before the launch leaves. There, the launch is
  judged as any (in Ask, that machine's own request comes after).
- **A routine the bot makes with a model named** follows the same rule, on the list of its sessions, and keeps
  the line's provider and effort. What a bot it creates runs on, a review and the judge are not concerned.
- **For a version before**, the model, the provider and the effort of `models` are the first line's
  (of the sessions, for helpers that follow them). A bot that had one model set has a list of that
  one; a client of before that changes the model changes the usual one, and leaves the rest of the list.

### The models proposed for it

Flottille proposes the lines of a list (`bot.suggest_models`, `flottille bot suggest-models`), for a bot or
for one that is not made yet (#2797). One to three, by one rule for Claude, Codex and OpenCode:

1. the main program's recommended model, "Most of the work": the usual one;
2. its small, quick one, when it has one, "Small, clear tasks";
3. the recommended model of a second program, "A second look at hard work".

- **The main program** is the bot's own, on the bot's account. With no bot, it is the one chosen for new sessions, else
  the first one turned on, as long as it is ready and signed in. The second one is the first of the others, in the order of
  "Providers" (`docs/agents.md`), that gives a model.
- **Only what a program said it offers**, for the account that is signed in: no table by plan, no version of a
  model. Which one it recommends, and what that says of the plan, is in `docs/agents.md` ("What a program recommends").
- **The small one** is known by the name of its family (`SMALL_FAMILIES`: Claude's `haiku`, Codex's `luna`), the
  newest one offered. OpenCode has none: it offers the models of many makers.
- **A program that is not ready, not signed in, or never said what it offers gives nothing**, and it is said
  (`without`). When it is the bot's own, nothing is proposed: another is never put in its place as the usual one.
- **It proposes, and writes nothing.** What the user chose is never changed later.
- **A bot of another machine** has what that machine proposes, by the same method.

### What a new bot starts with

The user says once, in Settings, Bots, what the bots to come start with: a model of their own, and the
lists of their sessions and of their helpers, in the form above, proposed by the same rule. A bot
made with a choice of its own keeps that choice, part by part; one made keeps what it was made with,
whatever is chosen later. While nothing is chosen, a bot starts as the providers say. A model that
cannot run any more when a bot is made is left out. New bot's form opens on it, that of the machine it
runs on: what it shows is what the bot gets, and it is no change of the form. (`bot.starts`, `bot.set_starts`, `new-bot.toml`,
**[test]** `bot_starts.rs`.)

## Its provider

A bot runs on any provider its machine has enabled and ready, chosen with its model (#2667), one rule
for Claude, Codex and OpenCode: in New bot, in its settings, with `flottille bot create --provider` and
`flottille bot set --provider`, and by the bot that creates it (`bot_create`). One made with none named runs on what is
set for new sessions; what is set later changes nothing of it.

- **Its provider is its agent's** (`agents`), or the one that agent is about to go to: the settings
  read it there (`models.bot_provider`) and keep no copy.
- **Another model of the same provider** is taken by its next turn, in its own conversation: its
  process is let go at rest, or as soon as its turn ended, and the next one opens the same session on the new
  model. Never in the middle of a turn.
- **Another provider**: the bot changes place as a session does (`docs/agents.md`, "A change of
  account", "Another provider"). It stays the same bot (its id, its conversation, its memory, its
  tasks, its routines, its helpers and its sessions); its agent goes on in a new session there, from
  its last checkpoint and its latest messages, on the model its settings name. With its next turn, at once when something waits at
  its usage limit, never in a turn, and a change wakes no bot.
- **Its account** is one of its provider's: an account named for the one it leaves is not carried to
  the other, which starts on its active account unless one of its own is chosen with it.
- **A provider that cannot run** (not enabled, not ready, an added account not signed in), or that does not offer the
  model named, is refused with its reason, for the bot as for what it launches, and nothing changes. A
  bot is held to what a session of the same provider is held to, no more: on the program's first
  account, no sign-in file is no reason to refuse it (OpenCode runs with none, and Claude on macOS
  keeps its sign-in in the Keychain).
- **What it launches**: a model of its sessions or its helpers names its provider, on which they start.
  Left alone, they start on the bot's own. A launch that names a model and no provider looks for it there
  too, never elsewhere (`docs/tools.md`, "A model goes with its provider"). A model chosen before its provider was kept is one of the
  provider the bot ran on: it stays so when the bot goes to another.
- **The settings say what a change does**, in one line that unfolds under the choice while it differs from what the
  bot runs on (`runs_on` of `bot.show`): `Taken with its next turn. Its conversation goes on.`, or `It
  moves to Codex with its next turn: same memory and tasks, starting from a summary of the
  conversation.`
- **On another machine**, the providers are that machine's, asked of it (`provider.list`). One too old to
  say the provider of a bot offers the models of one alone, as before.
- **The phone** shows the three models with their providers' names, the usual one of each list, and changes none.

## Its account

The user chooses the account of its provider a bot runs on (#2574; each program may have several,
`docs/agents.md`, "Accounts"): with its model in the window (`reference/gpui.md`, rule 15), when it is made and in its settings, beside its
model on the phone, and with `flottille bot set --account <name>`. Each is offered with how much of it is used, once a session on
it said it. With one account there is nothing to choose, and nothing is shown.

- **The active one**, by default, whichever it is ("The default one" in the window and on the phone): a bot that names none follows it when the user
  makes another one active, where a running session keeps its own. A bot made before this setting
  keeps the account it was on, which its settings then name when it is not the active one.
- **It stays the same bot**: its id, its conversation, its memory and its tasks; its agent goes on
  in a new session there, from its last checkpoint, the user's messages and its latest ones, as after
  a session that was lost (`docs/agents.md`, "A change of account").
- **A change wakes no bot**: one with nothing to do takes the account chosen with its next turn. Its
  settings, `bot show` and its page name it from now on, and the account it leaves can be removed.
  At its usage limit, or with something waiting, it goes on there at once; in a turn, once it ended.
- **No bot is moved to an account that cannot run now**: an added account made active before it is signed in, say. The
  bot stays on the one it has, its settings say `Work 1 · not signed in`, and it moves by itself with
  the next thing it has to do once the user signed in.
- **At its usage limit, the change ends its wait**: it goes on at once with the message that limit
  refused and all that waited, once. The bar over its composer leads there: its "⋯" has the bot's
  settings, which open on its account, while there is another.
- **An account signed out or removed**: the bot does not start; it says so, as for a login that
  expired, what is written to it waits, and it goes once the user writes to it again or chooses
  another. Its settings show the account `not signed in` or `removed`: it never goes back to the
  active one by itself. An account a bot runs on is not removed: the refusal names the bot.
- **Only the user chooses it**: no tool of a bot changes its own account, nor names that of a bot it
  creates. A session or a helper it launches runs on the account the user asked for, when they did
  (`agent_launch`'s `account`, `docs/agents.md`, "The account of a launch"). Left out, they start on the account it is on then, and those of another
  provider on that provider's active account at each launch: its settings name the account of its own
  alone, so it holds no other, and the removal of one names a bot only when it runs on it.
- **On another machine**, the accounts are that machine's, asked of it. One too old to say them
  shows no choice.

## Its face

A bot whose look is a face has round eyes on its head, in its colour, and a mouth when its look
says so (`"mouth": true`; none by default, and then the face is drawn as without the option); the
face is one model, `crates/flottille-face`, which the window paints (`crates/flottille-window/src/face`; its prototype `docs/research/face.html`). Its
expression is the first of these that holds:

| The bot | Its face |
|---|---|
| its machine is off, and nothing else | offline |
| its process starts, or its context is compacted | loading |
| something of it waits for the user: a question, a request held for them, a vault entry asked, its turn over or not | asking |
| its turn failed, its process died by itself (until it is back), or its account is signed out, until it works again | error |
| it waits for its usage limit to be over (`design.md` §5.9) | blocked |
| its own turn, whatever it does in it | busy |
| a message of it the user has not seen: the notification centre's unread `told`, seen on any machine | unread |
| at rest, a session or an agent it launched works, on this machine or another as that machine's lists say it | waiting |
| at rest | awake; asleep after ten minutes with nothing that changes |

A bot whose process is not running because it rests (released, or not started since Flottille was)
is at rest, and dozes after ten minutes: it is never offline.

**A face says its state by its expression and its moves alone**, with no sign nor object added to
them, at any size, for any client (#2381). What it may wear (below) says who the bot is, never what
it does.
What a row or a header says beside it is theirs.

The expression is one answer, the daemon's (`expression` of a bot, `bot.state`, by
`flottille_core::bot::FaceMoment`): the window, the phone and `flottille bot face`
show it and compute none. Another machine shows the one the bot's machine says, sent over the
link in a message of its own (`faces`, `docs/remote.md`), which a machine of before refuses alone:
its bots are listed with no face, and a window gives theirs by their state and what waits
of them, as it did. A machine of 0.7.3 or before, which has no face for a bot that waits
nor for a message not seen, is told busy and awake, and so is a phone or a window of then served over a
link. Faces kept from a machine are forgotten each
time it links again, so that one gone back to an older version shows no face of before; and when a
machine goes off, the faces of the bots with child sessions there are said again. A change of the
face alone is said to the other machines by that message alone, and a window changes that face
alone, with no read of the rest; a read begun before it does not undo it. Which sessions work is
read only for a bot at rest, once for all the bots. `unread_since` says when the newest message not
seen came, whatever the expression: a message told in the middle of a turn is said at once (`busy`
with its time, which the next turn keeps), a message seen is said gone at once too, and it is
`null` only when nothing is unread. A face is unread because its expression says so, never because the
time is given; the unread face is tired ten minutes after the message, whenever a window opened,
not after the turn. A message told while its bot's page is in front is read as it comes and is
never said.

**Reactions.** Over any face but asking (and off), a moment plays once, for a few seconds:

- **done**: its turn ended well after a minute of work or more, a pull request it or a session it
  leads follows is merged, or its red checks are green again, a task of it is done;
- **error**: the checks of such a pull request failed, a merge it or a child session of it asked was
  refused or failed (a conflict), a session it launched failed, a command it left in the background
  and waits for failed (never one inside a call: a search that finds nothing exits with 1 too).

The daemon says it in an event of its own (`bot.reaction`), and the bot is asked nothing. Two are
thirty seconds apart: of those that come sooner, the last is said once they are over. It is no
state: no answer repeats it, and a client that was not there does not play it (a window plays none
older than five seconds). It is said on every machine; what happens on another machine than the
bot's (its session there fails, a pull request followed there is merged) is told to the bot's
machine, which says it as it says its own.

**How each lives** is the prototype's, number for number (`docs/research/face.html`, which says of
each what it means and draws it): a resting look, blinks, and *acts*, short scores that start and
end at nothing. At rest it looks aside, hums, takes a breath, now and then yawns; asleep, one slow
breath at a time; busy, it talks to itself, phrase after phrase; waiting, it watches something go
by; unread, it cannot keep still, in a crescendo that ends on a sigh and starts again, until it is
tired; error and done each have three starts. An act is drawn by weight, never the last one again
nor two in turn, a rare one about one time in twelve, each time another way and with other numbers.
All of it comes from one generator, whose seed is the bot, by its machine and its id: two bots in one
state do not move together, and the same seed gives the same acts in every port. **Only the open
bot's face lives in the window** (#2681): the one beside the field of its page. Every other (in its
row, in the switcher, beside its sessions) is a picture: no blink and no act, but a change of its
state eases in and what went well or wrong plays, the pictures of one bot together
(`Face::still`). A face of no bot (New bot's heads, a look's preview) has a life of its own.

The faces of a window are drawn on one clock (`clock.rs`), with the spinner, the pulsing dot and a
running thought's time: at most thirty frames a second whatever the screen, fifteen while the
window has not the focus, one frame for all those that move at a tick. The acts of what
lasts (awake, asleep, waiting, blocked, error, an unread message once it is tired) are slow, and
drawn at every other tick, the blinks at each (`AT_EASE` in `face/mod.rs`); busy, loading, asking
and a message just come are quick, and keep to each tick. The phone's faces keep to the same ticks.
Between two acts and two blinks a face draws no frame, off it draws none at all, and one out of
sight (scrolled past, under an edge) asks for none, nor does one in a window nobody sees, as far as
the desktop says it (minimised, on another workspace or behind another window: Wayland's `suspended`
state, X11's visibility). Busy and unread move most of the time: that is the drawing. Each face is a view of its own,
so that a frame of it redraws it alone, not the list around it; a row drawn again keeps a face's
built drawing when its pose did not change. A page with a composer is such a view only while its `/`
list is closed (the list is drawn over the page, deferred, only while it is open or folds away).
With reduced motion an expression is a still, a reaction too, and a change jumps. A face is shown
in the sidebar's rows (50 px), beside the field of its page (84 px, 68 on a narrow one) and beside a session's
row of its child sessions (14 px, the slot's own size). New bot and its settings show the face being
chosen, large, over the grids that choose it ("Choosing a face").

A colour of the palette is drawn in its own shade, the same in every theme. Any other colour
(`#rrggbb`) is drawn by one rule, the face model's `free_shade`: its
hue and saturation kept, its lightness (HSL's) held between 0.45 and 0.72, the band every shade
of the palette is in (`FREE_LIGHTNESS`). Darker, the near-black eyes would sink into the head;
lighter, the white glints would. As the palette's, the shade is one for every theme; an icon on a
free colour takes the same shade, light enough for its dark glyph. The look keeps the colour as
picked.

With a mouth, each expression has its own, which its acts move (a syllable opens it, a breath
rounds it): at rest, a short line with its corners just lifted; asleep, a small "o"; busy, a flat
line that talks; waiting, a short line following the gaze; unread, a short slanted one; asking, a
round "o" that pops at the alert; error, a drooping wavy line; blocked, a tight zigzag; loading, a
small "o"; offline, a thin dim line; done, a soft line with its corners lifted, after a short breath
out while the head nods and the lower lids rise into a content squint. Every mouth is one band of 24
points, so each morphs into the next as the eyes do; it moves with the head, a blink pushes it down
a little, and it never leaves the head. Turned on or off it grows in or out over 0.4 s while the
eyes rise or sink by one unit.

**Two drawings are in the model.** The window, the command line and a notification draw the new faces
(`Life::of`, #2695); the phone draws those of before (`Life::new`, `docs/research/face-worn.js`) until
it takes the new ones (#2717), and the three sailors are drawn as they were. What a new face has more of
is said here; the rest is the same for both.

**A new face is calmer** (`composed` in `model.rs`): the same states with the same meaning, but the head
goes less far (its hop by 0.38, its tilt by 0.42), a change goes straight to its end and never past it,
the mouth opens less (asking's "o" too), each eye has one glint whatever the size, and the acts are
slower and further apart.

**What tells one bot from another** is drawn by the model beside the head, the colour and the mouth
(`look.rs`), from the validated prototype: nine heads; five eyes, with how far apart they are, lashes and
eyebrows as choices of their own; five heads of hair in five colours, the beard's and the brows' too;
seventeen hats, two pairs of ears, an antenna and a sprout; whiskers and a muzzle; glasses and a beard;
seven outfits; and seven tempers. Each has a name in lower case that never changes, which a bot's look
keeps ("Its look"). A look that is chosen always has a temper, `calm` when nothing else is.

- The eyes are kept through every expression, which cuts its lids into them. A heavy lid lifts in
  those that look at the user.
- What is on the head trails its moves on a small spring; ears stand up or droop with the expression.
  **A hat sits on the brow of any head** (`worn/redrawn/hats.rs`): what it covers of the head is cut
  away. It takes other inks on a head too near its own.
- **Hair is a piece of its own** (`hair.rs`): it follows the outline of any head, and under a hat only what
  comes out of it is left. Glasses are over the eyes, a beard leaves the mouth free, and an outfit
  (`outfit.rs`) is cloth cut from the foot of the head, its neck under the mouth, which goes down with a
  mouth that opens.
- A face is set in the box of a plain one so that all it wears shows, at rest in every expression and on
  every head: lower, then smaller when that is not enough, one size through all its expressions
  (`fit` in `worn/redrawn.rs`, told from what it wears; a table for a face of before).
- A temper has its own acts, their pace, its posture and its way to begin and to end a move, at rest
  and at work only. In every other expression it changes nothing: the state is read first. No choice
  changes when an act or a blink comes in those.
- A change eases in: the eyes and a colour of hair over 0.4 s, the posture over 0.6 s; what was worn
  shrinks away in 0.14 s, then what is worn grows in 0.36 s.
- **A piece of before is drawn as the new one nearest to it** (`MOVED` in `pieces.rs`): the same thing
  drawn again, else the same idea, else nothing. A head and eyes always have one. That is how the window
  shows a look a phone, another program or a machine of before gave.
- **"Surprise me"** (`Shuffle` in `part.rs`) keeps what is locked, never gives the same look twice, and
  never one that would be taken for another bot's: it counts what the eye sees (what is on the head 2.5,
  the colour 2, the head, the hair and the outfit 1.5 each, the rest less) and refuses under 3. One in
  three is plain: a head and its eyes.
- **The hat of a role** (`hat_for`) is the one with the most of its words in the role, in English and
  in French, a word whole or a plural, those that say something else as often left out; none when
  nothing is found. No model is asked.
- **What a frame costs** is measured in the window's code (`what_a_frame_costs` in `face/mod.rs`).

**Three whole looks**, sailors, are in the model beside the choices (`Sailor`): the deckhand, the old
sea dog and the elegant one (`deckhand`, `sea-dog`, `dandy`), each with a head, a hat, a mark and
habits of its own at rest and at work (it rolls as on a deck, looks at the horizon, pushes its cap
back, chews, winks). No family lists what is theirs, no bot's look has it and no surprise gives it:
`flottille bot face --look deckhand` draws one, and nothing else shows them yet.

A face that is off lets what is behind it show: with something worn, its layers are laid first and
dimmed as one (the window cuts them into pieces that do not overlap, `face/dim.rs`).

The phone draws from the same model, with all a face wears (#2471): it has none of its own. Its core
(`crates/flottille-mobile/src/face.rs`) holds the life of each bot's face and gives, a call a tick,
the outlines to fill as one block of bytes, or its times alone when nothing moved; `Face.kt`
(`apps/android/app/src/main/java/org/flottille/app/face`) asks and paints them with Compose, on a
canvas in a layer of its own. A face scrolled away, on a page behind another or on a screen not
shown asks for nothing. A name this version of the phone does not know draws nothing in its place.
Another program shows the face too, by a sheet it only plays (`flottille bot face --sheet`), its look
and expression as data, a still the window's code draws (`flottille bot face`), or a port of its own held to the fixture of its version, which each
release carries (`docs/reference/face.md`). The phone's is in the Bots section's rows (22 dp), on the
bot's page (its header, 30 dp) and, still, in its notifications; a screen reader hears the state
once, in its row's description. A frame of a face draws its own layer again and recomposes nothing
around it, and it keeps its drawing and its paths while what they are built from does not change.
With the system's animations off it is a still, and it stops when they are turned off while it lives.

## Its look

The look of a face is `{"face": {"head", "colour", "mouth", "eyes", "top", "mark", "temper"}}`, in the
store and in the protocol, by the names `flottille bot looks` lists (those of
`flottille-face`, written nowhere else, each beside what the user reads for it). `flottille bot create` and `bot set` choose them (`--eyes`, `--top`,
`--mark`, `--temper`, `--hair` and the others, or `--surprise` with what `--keep` names), `bot_create` takes them, and the
window chooses them ("Choosing a face").

- **`none` is written, and a temper always has a value**, `calm` for a plain face: a face given by
  the command line, by a bot or by the window says all four, and so does one of which any is chosen.
  A face that says none of them is a bot's of before, or one a client of before chose.
- **What a look does not say, the bot keeps**: a client of before that saves another head says a
  head, a colour and a mouth alone, and loses nothing of the rest. The mouth is the exception: left
  out it is none, as that client says it. A face said without its head or its colour is a part of
  one: all it leaves out is kept, the mouth too (`{"face": {"top": "none"}}` takes the hat off alone).
- **What its face wears is kept beside its look too** (`bots.worn`): a bot that is an icon or a
  picture for a while wears it again once it is a face (`bot set --look face:egg:teal` too), and so does one whose machine ran a former
  build meanwhile, which drops the four keys. `bot.show` says it (`worn`).
- **A form sends what changed alone**: a head or a colour changed elsewhere meanwhile stays. A machine
  of before, whose `bot.show` says no `worn`, is told the head, the colour and the mouth each time.
- **Its face is a file of its own folder** (`face.png`, #2800): the face at rest and awake, 256 px,
  transparent around it, as the window draws it (`flottille bot face --png --size 256`, the same
  function). A bot whose look is a picture has that picture there; one whose look is a colour or an
  icon has none, as its tile is drawn by GPUI alone and no code without a window draws it. The
  daemon writes it when the bot is made and when its look changes (not its expression), writes it
  again at its start when it is missing or no longer the look's, and it goes with the bot's folder.
  It is no secret: the bot and the agents of its tree read it, by a command or a tool that takes a
  file, in any mode (the gate gives it as it gives the pictures it sent them), so that it can give
  its face to another program. Its instructions say where it is, in one sentence;
  the file of a bot of another machine is on that machine, and nothing crosses.
- **A name of a later version** draws nothing in its place, and is kept, here and on every machine.
  Only a name set here is refused, with those that exist; one the bot has already is not.
- **What only the new faces have** is said once it is chosen: `hair`, `hair_colour` (of the beard and the
  brows too), `beard`, `glasses`, `brows`, `lashes`, `spacing` (how far apart the eyes are) and `outfit`.
  `NEW_PIECES` of `flottille-face` names every piece offered, and a name of before is still taken, as the
  phone offers it: the window draws the new piece nearest to it. `bots.pieces` keeps the eight beside
  `worn`, which a build of before writes without them.
- **A machine or a client of before** draws the head, the colour and the mouth. It takes a look of 64
  characters at most in another machine's list of bots and refuses the whole list for a longer one:
  the rest is said in a message of its own (`looks`, `docs/remote.md`), which it refuses alone. A
  machine of before takes a face saved for one of its bots and keeps the three: the window compares
  what comes back with what it sent, and says that Flottille has to be updated there to keep the rest.
- **A bot of before gets a face of its own once**, at the first start of its daemon that knows them:
  its eyes and its temper, drawn from its id, and the hat of its role; its head, its colour and its
  mouth are kept, and all of it can be changed in its settings. The user is told once, in What's new.
  The store keeps that it was given one (`bots.worn` is no longer null), so never again, and a face
  anyone chose is never one of before. A look that is no face is left alone.

- **The bots that existed when the faces were drawn again were moved once** (#2695), at the first start of
  the daemon that draws them: each piece became the new one nearest to it (`Look::redrawn`, the table
  `MOVED`), or nothing; the temper, the colour and the mouth stayed, and a look that is no face was left
  alone. The look a bot had is kept beside (`bots.look`, the new one in `bots.moved`), so that a build of
  before run on the same store draws it as it was; it goes once the user chooses another look. What's new
  says it once.

### Choosing a face

**The maker** (`crates/flottille-window/src/face_maker.rs`) is unfolded by **Change its face**, under the
bot as it will be at the top of its form ("The form of a bot"):

- **Eight families**, one shown at a time: its head, its colour (then any other colour, in the custom
  swatch), its eyes (how far apart they are, the lashes and the eyebrows with them), its hair (and its
  colour), what is on its head, its face (whiskers or a muzzle, glasses, a beard, and the mouth, a switch), its
  outfit, its temper (`FAMILIES`).
- **Each tile is the whole bot with one piece changed**: only what would hide the piece comes off, the
  hat for the hair, the glasses for the eyes (`Part::ground` of `flottille-face`). A colour is shown
  alone. The tempers have larger tiles, with their names. The one chosen is ringed. The name of the tile under
  the pointer, else of the one chosen, is over the grid, and each says its own to a screen reader.
- **The hat of the role** ("Suggested") slides to the first place as the role is written, and is offered
  under the bot's name ("Chef's hat, for this work?"). It is never put on by itself.
- **Keep** has "Surprise me" leave the family as it is. What is chosen by hand keeps itself. In a bot's
  settings the head and the colour are kept at first: it is known by them.
- **Surprise me**, under its name, gives a face never given before, unlike those of the user's bots on every
  machine, one in three plain; when nothing new is left with what is kept, it says so.
- **Shown as**, under the families: a colour, a face, an icon or a picture, one of them and never two.
- **The keyboard** goes through a grid as through a group of choices: one stop of the Tab key, the
  arrows, Home and End choosing. The option chosen is brought in sight; where none is, a screen reader
  is given the first.
- **It costs no frame at rest**: a tile is a still picture, built again only when what is under its piece
  changes (`face/picture.rs`; once a colour being picked rests), each grid is a view of its own, only the
  large face lives, and the temper looked at, which shows its habits. Nothing of it is built while it is
  folded, nor once the dialog is closed.
- It is kept with Create or Save, as the rest of the form.

**On the phone** (`FaceMaker.kt`, #2471), in a bot's settings when its look is a face: the large face
with **Surprise me**, then a row a family with what the face has of it, its padlock, and the mouth. A
row opens the sheet of its grid, under the large face, in the place of the settings (#2713). The families, their order and words, the hat
suggested and the surprises are the crate's (`flottille_face::Family`, `Surprise`), those of the faces
of before until #2717, and what is saved is what changed alone, with the same words for a machine of before. A
free colour is kept but not picked there; the kinds of look are chosen in the window.

What is being changed in the sheet, its padlocks and the grid that is open are kept through a
rotation, a change of theme and the end of the process, not the faces "Surprise me" already gave.
While it is saved it is not edited, and an answer that comes late closes only the opening it was
asked from. Back goes from the grid to the settings, then out of them.

## Machines are one

A bot runs on one machine, chosen in its settings, this one by default (`docs/research/bot.md`,
"Machines are one"). It is chosen when the bot is made: New bot offers the user's machines that run
agents, and the command line makes it on another with `--machine`; the request goes to that
machine, signed and carried as any request. The settings say the machine it runs on. **Moving a
made bot to another machine is not built yet**: its conversation would have to travel with it, and
its agent's own session, which its provider keeps on the machine it ran on, cannot.

Every machine lists every bot (`bot.list`), as a session of another machine is shown: a runner
tells the machines it links to its bots, light (name, look, state, mode, default, and the first
words of the last thing it said to the user, 120 characters at most), never the rest of its
conversation, its role nor its picture, which are read from its machine when they are shown (what
a bot is for the others, its role in one sentence, its scope and whether it is set apart, goes
apart, for their bots alone: "Bots between them"); the
list each machine keeps of them stays until that machine says it again, whatever else it says
meanwhile (its sessions, its projects) (#2105). Its methods go to its machine. While its machine is off, it is `offline` everywhere it is shown, and
what waits for it waits there; it comes back by itself with its machine.

## In the window

- **The bots head the list** (#2679), above the user's sessions and the projects, under no heading and
  never folded; New bot is the "+" beside the window's name. While there is no bot, a quiet line in
  their place says `No bot yet.`, which folds away when the first comes, and while the page beside it
  says it ("No bot yet", below). A line per bot, 60 px high:
  its picture in a seat of 42 px (a face is drawn at 50, past its seat, so that its moves have room),
  its name and, at the right, when it last spoke (`16:52`, `Tue`, `12 Dec`), then under them **its last
  words**: the last message it told or question it asked the user (`last` of `bot.list`,
  `docs/protocol.md`), cut in the line, in the text's ink until they are seen, faint after. While it
  waits at its usage limit, until when takes their place; a bot that said nothing, or of a machine of
  before 0.8, says how many of the sessions it launched are open (`2 sessions`). Its mark is at the end
  of that line. A right click on the row opens the same menu as its page's "⋯",
  from the same code (#2042).
- **Its machine** (#2101): a bot of another machine says so on its row as a project's row of
  another machine does, the machine's mark (its icon in its colour, its badge, its name and state
  in its tooltip) after the bot's own mark; its page's header has its icon alone after its name; a bot of this
  machine has no mark. With **Group by machine** (the Projects heading's menu), the bots are
  grouped as the projects are: a heading per machine with its mark, this machine first, each bot
  under its own, the rows sliding there and the row's mark folding away (the heading says it); a
  heading of a machine that is off is greyed. The headings do not fold, as the section does not.
- **Hide on this machine** (#2101), in its row's menu and its page's "⋯", as for a project
  (`docs/design.md`, "A project can be hidden on one machine"): the row folds away with its gap and
  unfolds again when it is shown. It is this machine's view alone, kept by this machine's daemon
  (`bot.hide`, `bot.hidden`, `docs/protocol.md`): it hides nothing on another machine's window,
  sends nothing to the bot's machine, and leaves the bot as it is, whichever machine it runs on. If
  its page is in front, the next shown bot's page opens, else the first project's; the window does not
  open on the page of a bot hidden since. Its page, opened from a notification or the switcher, stays in
  front whatever else is hidden or shown, and its menus offer **Show on this machine** instead. A
  removed bot leaves the list. When every bot is hidden, the section says so in one faint line,
  `Every bot is hidden on this machine`, and nothing else. While a question or a request of it waits, it is back in the sidebar, and
  rings as it would (#2625), and the quick switcher still finds it under Bots and opens its page.
  Settings, General, **Hidden** lists it with the hidden projects, its **Show**
  bringing it back; `flottille bot hide|unhide <bot>` and `bot list --hidden` are the same methods.
- **The quick switcher** (Ctrl K) finds it under **Bots**, by its name, the first words of its role
  or the projects it works in (`docs/design.md` §10). The role of a bot of another machine is read from its machine
  (`bot.show`) once it is listed and its machine is on, again when its settings change there, and
  30 seconds after a read that failed.
- **Its state is said once** (#2112, the window's rule): working (its own turn, or a session it
  launched works), at rest, needing the user (a question or a held request of its waits for the
  user, or a session it launched needs them), its machine off. A bot whose look is a face says it
  by its face alone: no spinner and no word on its row or in its header while it works or rests.
  What a face cannot say is said by its row's mark only: the pulsing dot while it needs the user,
  the dashed ring while its machine is off. A bot whose look is a colour, an icon or a picture says
  its state by its row's mark (a spinner while it works, the pulsing dot, the dashed ring, nothing
  at rest). Its header says no state: a bot of another machine has that machine's icon after its
  name, named in its tooltip; that it is off is said by the card over the field (#2681). Each mark unfolds and fades in, and folds away and fades out, one
  taking the other's place.
- **Its unread mark**: from the moment it tells a message the user has not seen (its page not in
  front in a focused window) until its page is seen, its row shows the small dot a session's row
  shows for something new, when no other mark takes its place. It is its notification's
  unread, counted once: seeing its page reads both.
- **The form of a bot** (#2696) is one, in New bot and in its settings (`src/bots/form.rs`): the bot as it
  will be, its name under it, **Surprise me** and **Change its face** ("Choosing a face"); **What it does**, a
  text, with three examples to press while it is empty; **Where it works**, everywhere or in some projects,
  each with its picture; **Runs on**, the machine, when the user has more than one that runs agents; **What it may
  do alone**, its mode; its **Models** ("The models it may use") and, with its own, its account. Its settings have
  **More** besides, folded: whether it talks with the other bots, when a task is stuck, past which size it
  sums up its conversation, its routines and its machine.
  **New bot** opens with a face drawn by chance and a name from a short list, none that a bot of the user's
  has, which "Surprise me" changes until the user writes one: an example pressed, it can be made.
  **A form closed keeps what was written or chosen** until the application closes: New bot opens on it again,
  with **Start over**; settings closed with changes say so in a toast, with **Go on**, and have **Undo changes**.
  **A bot changed elsewhere meanwhile** is said in its settings, what is being changed left as it is, with **Read
  it again**. A picture chosen is
  shrunk by the window to the 128 px square before it is sent, so a large file reaches another
  machine; one over 2000 px on a side, or one that cannot be read, is refused with its reason.
- **Its page is its conversation** (#2681): a header of 64 px over the whole page, with its name (and
  the icon of its machine when it is another), where it works, then its work's button and its "⋯";
  the messages, in a column of 720 px; the composer, whose placeholder is `Write to Ada…`, with its
  living face at its left, 84 px, its foot by the field's (its avatar when its look is no face).
  The column is in the middle of the talk and always leaves the face its room; on a page of 560 px
  or less the face is 68 px and closer (`session/column.rs`).
  **Where it works** says its projects (`atlas, garden`, `atlas and 3 more`, `All projects`); a
  click lists them, each opening its page, over **Change**, which opens its settings. Of a bot of
  another machine, it is read there. A passage quoted in a message to it
  is a session's in every way (`docs/design.md` §10, #2428): its chip in the field and in the
  message sent, a click on it back to the passage. Before anything is said, the page
  says what to write (`Tell Ada what you want done: it launches sessions in its scope, follows
  them, and writes here when one lands or needs you.`), which folds away at the first message
  (#2043).
- **Its messages are its `tell`s** ("What the user sees"): by default the page shows them, the
  user's messages, its questions' and tasks' cards, its exchanges with other bots and Flottille's
  own lines, nothing else. Its
  work (its steps, its own text, what woke it, the reports it reads, its messages to sessions,
  `↑ to «session»`) shows only with **Show its work**, its ⋯'s switch, remembered per bot; it
  unfolds and folds away at once.
- **No line of its work stands between its messages** (#2325), with Show its work off: they follow
  each other as in any chat, whatever woke it.
- **Each message it told has its time above it** (#2526), small, quiet, at the left, always shown:
  `16:12` today, `Yesterday 18:40`, `Monday 14:05` within the week, `12 December 14:05` before, in
  the machine's own hour format (its locale's, `4:12 PM`). It is nearer to its message than to what
  is above. The whole date is its tooltip, and the line under the message does not say it again. As
  the days pass, an open page says them (`Yesterday` becomes `Monday`), its messages not drawn
  again.
- **A message of the user's has a centred time before it** where at least 30 minutes passed since the
  message before (the bot's or the user's), or the day changed, in the same words; its own time is in
  the line under it. The times stay with Show its work on, and what the bot wrote without telling it
  has none above it.
- **Its work is one gesture away**: a message it told has, beside Copy (under the pointer, or once
  the Tab key reaches it), **See its work**, which unfolds above it all it did
  since the message before (its or the user's), what woke it read as with Show its work on, and
  **Hide its work**, which folds it again. A message that nothing but its own `tell` led to offers
  none. Work that led to no message is seen with Show its work only.
- **Its page never opens empty** (#2334): while what is read and shown does not fill the height of
  the conversation and a little more, the page before is read by itself, one at a time, up to the
  start of the conversation. Pages that are all hidden work are passed over, away from the
  window's thread, at most eight before what they hold is folded. The last message is at the
  bottom from the first frame and stays there while earlier ones come above it; past 200 ms,
  `Loading earlier…` says so. The same once Show its work is turned off, on a session's page, for
  a bot of another machine and on the phone.
- **The phone's page reads the same** (#2344): the times are the window's, by the same code, on the
  phone's clock and in its hour format; **See its work** and **Hide its work** are in the menu of a
  long press on a message it told (`docs/remote.md`, "The session page, as built").
- **What woke it reads as words**, with Show its work on: a quiet line between its messages, what
  it was told folded under it a click away: `woken · «Fix the login» asked a question` (a child session of it or
  one of its agents: `ended`, `failed`, `went idle`, `reported`, `waits for you`), `«Ship the export» has
  not moved for 3 days`, `woken by app.timer, Finished` (another program it listens to, each event's
  name once), and `routine · PR digest` with the run's summary under it. A report
  names its session by its title, `Report from «Fix the login» ›`, which opens that session's
  page (another machine's session by its id there), and is read whole.
- **While its machine is off**, its row has the dashed ring for its mark, and a card over its
  composer says it, once on its page: `server is off, and Ada lives there`, then `You can read
  everything. What you write goes when it is on again.`, with **See Machines**; it unfolds as the
  machine goes off and folds away once it is back. What is written meanwhile waits on this machine, marked `Queued · server is offline since
  22:14` where it was written, and reaches the bot once its machine is back, as a message to any
  session of that machine does (`docs/remote.md`, "Machines are one").
- **Its "⋯"** (and its row's menu): All its sessions ("The sessions it launches"), Settings… (name, role, mode, models, after how many days a task
  counts as not moving, whether it talks with the other bots, scope, look, and the machine it
  runs on; its scope offers the projects of its machine, read there), Notebook (its notebook, read only, scrolled in the kit's dialog, read from its machine;
  nothing of it is on its page), `Routines (n)` (how many
  routines it owns: it opens the Routines of their project, showing its own with `Show all`; they
  stay in its settings too), Memory (its own memory, read
  from its machine: the list and actions of a project's Memory tab, its entries alone), What was done
  (between two days, in the projects of its scope, [`done.md`](done.md)), Show its
  work (a check that shows its work beside what it tells, "What the user sees"), Hide on this machine, and Remove bot…, the danger entry after a line (the one confirmation, which says that
  its conversation, its settings and its own memory go with it, and that what it noted in a
  project's memory and the sessions it launched stay). No Stop, no Start. Save sends only what
  changed. What it does is seen, and said by no toast: a bot made opens its page, one saved shows
  its new name and face; after a removal the next bot's page opens, else the first project's.
- **Its scope in its settings**: "All projects", or, switched off, the projects it covers as
  chips, each of which can be removed: none is forced. The list unfolds when "All projects" is unticked and folds away when it is ticked.
- **Its questions** are the real ask card in its conversation: its options, several questions,
  "Something else…". Its row's pulsing dot says it needs the
  user, and a click on the row opens its page.
- **Its rail** (#2124), **its work**: the session's rail, a sheet on the phone. **Where it stands is
  chosen by the size of the sheet** (#2681), the page's own room and never the window's: at the
  right of the talk, 340 px, from 1080 px wide; else over the talk, as wide as the page, its tasks,
  what it did lately and the rest beside each other, from 1180 px high; else in a bubble under its button,
  as on any page of 560 px or less. Its header's button (**Its work**), filled while it is in
  sight, says what it holds (`2 tasks · 1 helper`), closes and opens it, its room easing to nothing
  and back, what it holds fading with it. While something
  waits for the user in it and it is closed, the button has the mark of a session's too, the amber
  "!", which fades in and out (#2327). Closed, nothing of it is drawn. The choice is kept for the bot by the window's state, under a key of its own
  (`window.set`, `rail:<bot>`) that no other window's write erases, asked again when a write
  fails; untouched, the work is open while the bot has some, and closed while it has nothing at all
  (#2682), opening by itself with the first. Until the window read the choice, and the first time whether
  the bot has work, nothing of it is drawn. The bubble is closed until it is
  asked, and Escape or a click elsewhere closes it. Its tasks, and one more section each while
  it did something lately, has a helper, has something coming, launched a session and listens to
  something, **open at first, what they
  hold folded** (#2251), the heading of its tasks, its helpers, its sessions and what it listens to saying
  its count, folded or not. **All are in sight at once**,
  whatever they hold and however low the window is: a section scrolls inside past its share of the
  rail, fading at an edge that hides something, a shorter one takes its own height and leaves the
  rest to the others, and alone in having something, one may take the whole rail. The heights follow
  what the sections hold and the window in one movement, in the same frame (`rail_layout.rs`). A
  bot with nothing at all says so in one line (`Nothing yet. What Ada works on shows here.`). A click on a heading folds its section or gives it back,
  **kept for the bot** in the window's state, beside the rail's own open or closed
  (`rail-section:<bot>:tasks`, a key for each section, gone with the bot): it holds after Flottille starts again, for a bot of
  another machine too, and another bot has its own. What is unfolded inside a section is kept while
  the page lives. The bubble and the phone's sheet follow the same rule, the phone keeping its own
  folds. What the bot asks is above its field, never in its work (`docs/design.md` §10, #2683): the requests
  held for the user, the vault entries asked and its questions, in one stack. A bot with nothing else keeps its work
  closed. A click on the row of a bot that needs the user, on the line of a request in the conversation, or on its
  notification lights the card there. The
  sections:
  - **Tasks**: the open tasks in four groups (#2622), each a heading with its count that a click
    folds, the oldest first in each: **Waiting for you**, **Waiting for someone**, **In progress**,
    **To do**. A group with nothing is not there. To do is folded at first; what the user folds or
    unfolds is kept for the bot as a section is (`rail-section:<bot>:tasks-waiting-for-you`,
    `tasks-waiting-for-someone`, `tasks-in-progress`, `tasks-to-do`). A task's line says its state's mark (the
    spinner while it is in progress, the pulsing dot while it waits for the user, a person's
    silhouette while it waits for someone else, a filled dot when it does not move, a hollow one to
    do), its title, whole, on as many lines as it takes, without the key of a ticket it holds at its
    head (`SHOP-12 – `), how long ago it changed (`3h`), and a chevron. Under the title, on one line
    that wraps when it must: the sentence of what it is doing, as its machine says it ("What it is
    doing"; whom it waits for whole, what for cut in the rail's width), `Stuck 3 days`, its tickets and
    pull requests (`ABC-12, #409`). Its state is its group's to say, and a sentence that says the same
    (`Waits for you`) is left out. Every mark is in one box, so that every title
    starts on one line. A ticket or a pull request is a link: its page when
    known, else its detail in its project's lists, whatever their filters and search hide (a
    colleague's merged pull request); one not read yet opens once its list is, unless the user
    went elsewhere meanwhile. A click on the line unfolds under it its
    sessions, each a row that opens its page on two lines as the prototype draws it (its short
    title, then `{project} · {model} · {state} · on {machine} · {pull request}` on one line, never
    starting with a separator, the model cut first, then a long project's name; its pull request a link; its mark on the right,
    none at rest, both fading in and out; `No session yet.` when none) and
    what it watches, an eye and its words, each a row that opens what it follows in its project's
    lists. A task done or dropped leaves the rail, folding away: its card in the conversation is
    its history. `No open task.` when none.
  - **Done lately** (#2682): the tasks done in the last seven days, the latest first, a line each with
    when (`16:12` today, `Mon`). Nothing to press: a task's card in the conversation is its history.
  - **Helpers**: its own agents (#2125), those it started on another machine included, never a
    child session of it nor what is under one: each by the short name the bot gave it, wrapped whole,
    then what it runs on and does, and its "⋯" (Open its conversation, Stop) on a right click and
    as a button at the row's right end on hover and while it is open, whose click is its own; one
    that ends leaves the list, folding away. **Machines are one**: one of another machine has the
    same row (its machine's mark, `laptop · running`), its Stop sent to that machine as the page
    sends one of this machine's. The section goes with the last. The same list gives the
    count and the toggle's words.
  - **Sessions** (#2679): there while it launched one, on any machine, with a task or without: the
    rows of the list at the left (the title, the place, the state, the menu of a right click), the
    one that moved last first, then **Ended**, folded, from which one is taken up again.
  - **Coming up** (#2752, #2682, "What is coming"): there while something is: the next three of its
    dates and its routines together, by their hour (all of them up to four), each its name and when, in a
    few letters (`today 18:00`, `Mon 08:30`, `11 Jan 08:30`), then `5 more`. A click on a line, or on that
    one, opens them all over the page: its dates, each of which opens on the rest of its text,
    **Change** (its text, its day, its hour) and **Remove…**, which asks first, naming it and its date;
    then, under **Comes back**, its routines, each with its rhythm (`every day, next on Tuesday 07:00, on
    server`).
  - **Listens to** (#2549, "What it listens to"): what it listens to, a row each, the oldest first;
    the section unfolds with the first and folds away with the last. A row says its title and its
    last sign: when it last heard something (`2 h ago`, `Now, held back by its condition`), `Nothing
    heard yet`, or a tag, `PAUSED`, `TOO MANY` with the time. Its ear lights as something is heard.
    A click unfolds what it listens to (`app.timer · Finished`, `only when score < 60`), its note,
    its last three events with their time (`score 78, held back`; one of another machine names it,
    `on server · 2 h ago`), what the limit held back (`41 held back in an hour: Ada was woken 6
    times.`) and what was lost (`9 more were lost since 14:05: too many at once, or not readable.`),
    **Pause** or **Resume**, and **Remove**, which asks first. The bot makes and changes
    them, in the conversation. Where the bot's machine has no session bus, a quiet line under them
    says that it hears no program itself. Of a bot of another machine, the same, done there.

  A task's line unfolds and fades in, its title, its tickets and its state cross-fade, its sessions
  fold and unfold under it, it folds away in its group and unfolds in the other as its state changes, a
  group folds, unfolds, comes and goes with its tasks, a task done folds away.
- **Its tasks' cards**: the task's card in the
  conversation says its title (wrapped on words at the card's width), its state, or under the title,
  with the person's silhouette, whom it waits for,
  `Sessions · 2 launched · 1 running` (running counts the sessions that work now; none running is
  not said, and a card with no session has no such line) and `launched by Ada`, each session as a
  row that opens its
  page (its mark: a spinner while it works, a check once it ended, a dot while it waits for the
  user, a cross when it failed; its title, then `{project} · {model}`; on the right its pull
  request as a link that opens it in the default browser, else its ticket, and the pill
  `COMPLETED`, `FAILED` or `NEEDS YOU`, else its state in words), a row for each of its tickets
  (`Ticket ABC-12`), its pull requests (`Pull request #7`, a link when its page is known) and its
  watches (`Watching ticket #5: commented`), each unfolding as it comes and folding away as it
  leaves, its proof or its reason; it updates in place; until the task is read, its state and its
  count are skeletons. The card's changed lines cross-fade. While its task is open its header says
  `in the rail` and a click on the card shows the task there: the rail opens, Tasks and the task's group unfold and
  scroll to the task, which unfolds and rings its line. A task done or dropped is no longer in
  the rail: a click on its card opens its last session.
- **A bot another bot created** says it once, at the top of its conversation, in the quiet ink:
  `Created by Ada`; the line unfolds and fades in with the conversation, as every line of it does.
- **Its page has no mode, model or compaction control**: they are its settings' business.
- **A session it launches** has the same page as any session, and is a line of its bot's page, under
  its task and in **Sessions**, never of the list at the left (#2679): the bot answers for it, its line
  having the dot while one of them needs the user, and is the chosen line while one is open. Once
  its bot is removed, it is one of the user's sessions, as an ended one is in their Ended.
  Nothing marks it: no avatar on its row, which would read as if the bot were the one working
  (#2042); who launched it stays in the session itself. Its header says nothing of its parent, and
  its menus have no "Keep it for me".
- **The window opens on the page it was left on** (`page` of its state, `docs/protocol.md`), a bot's or any
  other; the first time, or when that page is gone, on the first project.
- **Made, it says hello** (#2696): its page starts with a greeting of Flottille's, its name and where it works,
  and three openings to press, each sent as the user's own message. A sentence of its role that gives
  it a routine ("Every Friday, …") is the first of them. No model is run for it: `bot.created` holds the facts
  (`docs/events.md`), the window has the words, and nothing of it is ever given to the agent. The openings
  fold away once the user wrote.
- **No bot yet** (#2692): with no bot on any machine and no project to open, the page is a boat on the
  water, one sentence and one button, **New bot**, which opens the same dialog as the "+" of the list.
  The water moves while something just happened (the page comes or changes size, the theme changes, the
  pointer passes over it, New bot is pressed, which fills the sails), falls back over six seconds, then
  lies flat, and nothing is drawn any more. With reduced motion, or on a machine that draws with no
  graphics card (Windows and Linux say it, macOS never does), the sea is flat and the boat still,
  always.

## In the Usage tab

Each bot is a part of its own: its turns are of the purpose `bot`, and the split by session names
it by its name.

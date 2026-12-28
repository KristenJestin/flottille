# Extensions

**Status: Specs (S1 to S6) and Review built, in 0.2.0; Connections and the rest are proposals.** S1 (#332) built the declaration and the registry,
activation global and per project, `extensions.toml`, `extension.list`/`set`, the data space and
the scan that the core names no extension, and Specs in the store with its statuses, lock, three
modes and tickets, from the command line. S2 (#333) built the tools an extension gives and the
Action trigger, and writing a spec: the `spec` tool, "New spec" and "Write the spec", questions and
answers, from the command line and the protocol. S3 (#334) built Specs in the window: the
renderer of an extension's tab of Settings and of its section of a project's settings (now a
page of Features, "In the window"), the
project's Specs tab, "Write the spec" on a ticket's row and a spec's page. S4 (#459) built the
ticket side. S5 (#336) built "Launch development" and the statuses read from what Flottille sees. S6 (#337)
built the amendments.
Review (#338) built the agents an extension launches and the depth exception, the composer
command, model slots and a subset of values as settings, overridable per project, an extension's
guidance, and the folded line of the tree. Connections (#560) built its daemon part: an app-wide
scope, the tables an extension's table declares, tools named at run time, its events in the
inbox and a block of the judge's prompt; #672 built its window (its page in Features, the form
and review dialogs, the call's card). The rest is a proposal. Written from a discussion with the maintainer
(November 2026), and settled with their answers of 2026-11-03 and 2026-11-07 ("Decisions taken"). No
question is left open but those in "Open questions".

Some of Flottille's features add a capability of Flottille's own on top of what it is: specs, the
compaction, a reviewer and a cold read, the Auto judge, later a handbook. Each brings its
settings, its agents, its pages and its triggers. Built one by one, each would add its own tab, its
own way of picking a model, its own guidance file, its own hooks in the daemon, and the core would
end up naming every one of them. This note makes them **extensions**: parts of Flottille that
declare what they bring, which the core runs, and which the user can turn on or off from their own
settings.

Extensions are **how Flottille is built, not something the user sees as such**. Each feature sits
natively in the app, where it belongs, and its settings are drawn with the same components as the
rest of Settings.

It does not describe a framework to write ahead. **Specs is the first extension and builds the
frame as it needs it**; the compaction adds what it needs, then Review; the judge, which works
today, moves into the frame last ("The order of the work").

## Words

| Word | Meaning |
|---|---|
| Core | What Flottille is without any extension: the daemon, the store, projects, workspaces, agents and their tree, deliveries, the gate and bare mode, the generic tools, the providers, the window's shell. |
| Extension | A part of Flottille, compiled in, that adds a capability of its own and can be turned off with Flottille still working. |
| Declaration | What an extension says it brings: settings and where they appear, model slots, guidance, calls, triggers, tools, the agents it launches, data, screens. The core reads it and runs it. |
| Place | Where an extension's settings appear in the window: a row of Settings' Features tab (with a title and an order among the rows) and its page, or a section of a screen that exists (the judge: Approvals). |
| Model slot | A setting that names a model: provider, model and effort, picked like the Auto judge. |
| Guidance | An editable text an extension's model follows, set inside a fixed text it cannot move, with Reset to default. |
| Call | One question to a model with no tool at all: input given by Flottille, output checked by the extension. |
| Trigger | What makes an extension act: an event of the core, a time, a gesture of the user. |
| Active | Turned on by the user, globally and, for an extension that touches a project, not turned off in that project. |
| Connection | An MCP server of the user's, declared once and run beside the daemon, which Flottille gives to every agent as one tool ("Connections"). |

## What an extension is, and what it is not

The test: **if it can be turned off and Flottille still works, it is an extension.** The judge is
the edge case: the gate is core, and the judge plugs into it to decide the calls to judge in Auto.
Without it Flottille works, Auto does not: every call to judge comes to the user.

An extension is:

- **Built into Flottille.** Its code is in Flottille's repository, compiled into the one binary,
  reviewed and tested as the rest. Nothing is installed, downloaded or loaded at run time.
- **Declared.** It says what it brings; the core renders its settings, picks its models, runs its
  calls, launches its agents, dispatches its triggers, grants its tools, keeps its data and gives
  its screens a place. The core never names an extension: a test holds it ("Data").
- **Under the same rules as the rest.** Every tool call of its agents goes through the gate; its
  models run on the user's own quota, through the user's own CLIs, in bare mode; what it does is
  recorded and emits events; its screens follow the rules of the window, motion included
  (`reference/gpui.md`).
- **Native in the window.** It has no "extension" to show: its settings are in the place it
  declares, drawn by the core with the components of the other tabs, and the word never appears in
  the window.
- **Off unless the user wants it** (see "Activation" for the defaults). An extension turned off
  does not exist for the user but for the switch at the top of its settings and one line saying
  what it does: no screen of its own, no tool given to any agent (the tool lists stay what they
  were), no trigger, no quota spent.

It is not:

- **A plugin of a third party.** Bare mode is the product: an agent can do only what Flottille's
  tools let it, and every call is seen by the gate. Code of someone else's **in the daemon** would
  run with the daemon's rights, see every conversation and every secret the daemon masks, and act
  where the gate does not look: it would end bare mode, whatever it promised. It would also make
  Flottille's interfaces a public contract to keep stable, bring a supply chain to trust, and put
  screens in the window that no rule of the window holds. Flottille is for one person; what they
  want added is added to Flottille.

  This is not a refusal of third-party tools. A tool of someone else's that runs **beside** the
  daemon, as a program of its own, is what the **Connections** extension is for ("Connections"):
  Flottille's own code, which the user points at an MCP server they installed. The server runs in
  its own process with the user's rights, trusted as a CLI the user installed is; the daemon never
  loads a line of it. The gate controls **what is asked of it**, never **what it does** with the
  rights it has: that is the limit of Connections, said where the gate's other limits are said
  (`design.md` §7.1, Full mode).
- **A role.** An extension gives **tools**, never a role: the session that writes a spec is a
  `lead` with the `spec` tool, not a "spec session". The agents an extension launches itself (a
  cold read, a reviewer) are workers with its instructions and its tools ("Agents an extension
  launches"). A new tool alone is not an extension either.
- **A way around the core.** An extension reaches agents, the store and the window only through
  what the core gives it below. It never spawns a process of its own (the servers of Connections
  are the user's declaration, spawned by the daemon as a run is, never by the extension's code),
  never writes the store outside its space, never draws outside its places.

## The declaration

An extension is a Rust value of the daemon (`crates/flottille/src/extensions/<name>/`) and, when
it has screens of its own, a module of the window (`crates/flottille-window/src/extensions/`). The
registry is one list, the only place that names them:

```rust
pub const ALL: &[&Extension] = &[&specs::EXTENSION];   // then compaction, review, judge

pub struct Extension {
    /// Stable: its settings' keys, its events, its methods, its store tables.
    pub name: &'static str,        // "specs"
    pub title: &'static str,       // "Specs"
    /// One sentence: what it does and what it costs. It is the line the settings show alone
    /// while the extension is off.
    pub sentence: &'static str,
    pub scope: Scope,              // Global, or Project
    pub on_by_default: bool,
    /// The label of its switch, what it does ("Review changes"), never its state.
    pub switch: &'static str,
    /// Where and how it acts, shown even while it is off; the words found elsewhere in the
    /// window are between `**`.
    pub usage: &'static str,
    /// Where its settings appear: a row of Features (its icon, its line, its order), or a section
    /// of a screen that exists.
    pub place: Place,
    pub settings: &'static [Setting],
    pub tools: &'static [Tool],
    pub triggers: &'static [Trigger],
    pub migrations: &'static [Migration],
    // Each kind below enters the type with the first extension that needs it.
}
```

Each kind comes with the first extension that needs it, named in its title; nothing is written
for an extension that is not being built.

### Settings (Specs)

The extension gives a schema: each setting's key, label, one line of hint, kind, default, and
whether a project may set its own value. The kinds come with their first need: a choice among
values (one, with the words that say each, or a subset) and a language (Specs), a switch (built
for Review's two doors, #783: `true` or `false`, off by default), a percentage, a number of tokens, a duration (the compaction).

The core provides:

- **Storage.** `$XDG_CONFIG_HOME/flottille/extensions.toml`, one table per extension
  (`[specs]`), holding `enabled` and its settings, editable by hand and refused key by key as
  `providers.toml` is (an unknown key, a value of the wrong kind, naming the key at fault). A
  project's switch and its own values are in the project's file, under `[extensions.<name>]`. The
  judge keeps its files as they are (decision 3).
- **Methods.** `extension.list` (every extension: name, title, sentence, scope, on or off
  globally and per project, its settings with their values, and why one cannot be used) and
  `extension.set {name, project?, enabled?, settings?}`, checked against the schema, emitting
  `extension.changed {name, project?}`. The user's door only: no tool of an agent reaches them.
  `flottille extension on|off <name> [--project P]` is the command line's.
- **One renderer** that draws every schema in the place the extension declares, with the
  components of the other tabs ("In the window"). No extension draws its own settings.

### Tools (Specs)

An extension declares a tool (`spec`, `review`), who gets it (the roots of a project where it is
active, or the agents it launches) and the actions each caller may use (the session writing a spec
asks questions, a development session proposes an amendment). The core adds it to those agents'
lists while the extension is active, through the path a forge or a tracker takes today
(`tools.md`, "When the tools change"), and removes it the same way. Every call goes through the
gate like any other; the extension's own refusals (a lock, a status) are the gate's, in every
mode, Full included. An extension can refuse a call, never let one through on its own: an action
it does not declare harmless is held as a call to judge, which the mode lets through (Full), asks
the judge about (Auto) or holds for the user (Ask).

As built: a tool is a `Tool` of the declaration, its MCP definition, `given` (who gets it, `To::Roots`
for now, and the actions of its `action` argument each may call), `harmless` (the actions that
read or write Flottille's store and nothing else, as the core's own reads: they pass in every
mode), `offered` (whether the project's settings still give it to those `given` names: Review's
`agents_start`, turned off, withholds `review` from the roots, and it leaves their lists as any tool does),
a `gate` function (the extension's refusal of a call, or none) and a `call` function.
`agents::tools_of` adds the tools of the extensions active in the project; the server serves them
as its own; the gate refuses an action the caller is not given and what the extension's `gate`
refuses before any mode is looked at, lets a harmless action pass and holds the rest as a call to
judge. A tool named as a core tool, or as another extension's, stops the daemon at its start
(`extensions::check_tools`): it never shadows one. Specs declares its six actions harmless: each
reads or writes a spec in the store.

### Triggers (Specs)

The extension names what it reacts to and the handler that acts. The core dispatches; the
handler writes the extension's data, sends a delivery, starts a session or a child, or runs a
call.

As built, the Action trigger is the declaration's `actions`: each is answered by the extension's
method `<prefix>.<action>`, reached by its name or through `extension.act {name, action, …}`. The
frame gives the handlers two acts of the core: `start_session` (a `lead` for the user in the
project's main checkout, started as `agent_launch` starts a root, its first message the
extension's, or in a workspace just made, where its first message waits until the workspace is
prepared; the extension's `before` records it before the agent is written, so that its refusal
leaves no agent, and its `started` then knows the session as its own, so that a daemon stopped
before the first message delivers it at its next start) and `tell` (a delivery of the extension's kind, `[flottille:<name>]`).

| Trigger | When the core fires it | First needed by |
|---|---|---|
| **Action** | the user asked for it: a button of the window, a CLI command, a protocol method (`extension.act {name, action, …}`) | Specs (New spec, Write the spec, Ready, Back to draft, Launch development, an answer) |
| **Core event** | an event of the core the extension subscribes to: an agent ended, a pull request opened or merged, a ticket changed (the items' rounds) | Specs (the statuses read from what Flottille sees, the ticket changed) |
| **Turn ended** | an agent's turn ended, with its context in use (`agent.usage`) | the compaction (threshold, maximum size) |
| **Agent timer** | a time the extension set for an agent has come; set, moved or cleared by the extension, dropped when the agent ends | the compaction (before the cache expires) |
| **Before a prompt** | the core is about to send a prompt to an agent between turns. Synchronous: the handler may run before the prompt goes, which then goes as it would have | the compaction (a message to a cold session) |
| **Composer command** | the user typed `/<word>` in a session's composer: run by Flottille, never sent to the agent | Review (`/review`) |
| **Decide** | the gate holds a call to judge in a tree in Auto. Synchronous: the gate waits for the answer (`allow`, or no verdict, which asks), within the call's time limit. At most one active extension may decide | the judge |

As built, a Composer command is done once, on every machine, its daemon restarted meanwhile
included (#2559): it is kept as it is taken (a delivery `begun`), its end is written in the same
transaction as its work (the agent it launches, or the change the extension says, `command_done`),
and what a daemon left `begun` is run again as the next one starts (`extensions::resume_commands`).
One that cannot be (nothing left to review) is said in the session's conversation, with why.

As built, the Core event trigger is the declaration's `heard`: each event name of the core with
its handler, which the core calls with the event's data once a round of the items stored it
(`extensions::heard`, from the items' `flush`); the handler checks that its extension is active
where the event is. Specs hears `item.changed`, `item.commented` and `item.closed` of a ticket a
spec covers, and tells the session writing that spec while it is a Draft. The core also hands
`agent.ended` and `agent.failed` (`{agent, project, reason}`) to the extensions as it ends an agent
(`tree.rs`); Specs hears them and `item.opened`, `item.changed`, `item.merged` and `item.closed`
of a pull request to read again the status of the specs under development. The rounds keep no description (`docs/tickets.md`), so a description edited alone
is no event: in the mode "the ticket is the spec", the next Ready finds it by reading the ticket
again.

A trigger never wakes an agent by itself: when an agent must be told, it is a delivery, as
everything else (`design.md` §5.2). A handler runs off the daemon's request path except for
Decide and Before a prompt, which hold what they decide on and nothing else.

### Data (Specs)

An extension that keeps anything keeps it in **its own space of the store**: tables named
`ext_<name>_…`, created by migrations the extension declares and the store runs in order with its
own. Only the extension reads and writes them; the core and the other extensions never do. They
are kept when the extension is turned off. The store holds it: while an extension's migration or
its space runs, SQLite refuses every statement that makes, changes, reads or writes a table outside
`ext_<name>_…`, and views, pragmas, attachments and the end of the transaction. What SQLite does
not say to the check is looked at before anything is kept: a table renamed out of the space, a
counter of the core changed, a table of the space that references one outside it. With no such
reference, no deletion of the core cascades into the space, and an extension's triggers fire only
inside it. A name is lower-case letters and digits only, so that no prefix holds another's (`a`
and `a_b` would share `ext_a_`). This holds the extension's SQL; its Rust code runs in the daemon
and is trusted as the core is.

The store counts each extension's applied migrations in `extension_migrations`. That table is made
when the store opens, after the core's numbered migrations, and never as one of them: a numbered
migration takes the next number, and while the extensions are built on a branch of their own, the
core's next migration takes the same number on `dev`. A store that ran one of the two would then
open as up to date under the other build, and never run the migration it is missing. The alpha
builds of Specs made this table as their last numbered migration, under the name
`extension_schemas`. The store recognises such a store by that name: it counts the store one
migration lower, runs the core's migrations it is missing, and moves the count to
`extension_migrations`.

An extension may also add facts to what the core says of an agent, under its own name
(`agent.tree`'s `extensions.<name>`): the spec a session writes or develops, the compaction's
cache state, a review's progress. As built, the declaration's `fact` gives it for the agents of a
tree at once, by agent (those it says nothing of left out), so that a tree of many agents is read
in a few queries; the window's session page shows Specs' as a "Spec" line of its rail, which opens the
spec's page.

**The core names no extension**: a scan of the daemon's core modules refuses an extension's name
as a module path or an identifier outside `extensions/` and the registry, as the window's rules
are scanned (`window_rules.rs`), shown a sample of the wrong code first. It comes with Specs, with
the judge as its one known exception until the judge moves ("The last step").

### Screens (Specs)

The window's shell offers places; an extension's window module fills them, built from
the components of the kit (`gpui-design-system`) and under the rules of the window.

- **Its settings, in the place it declares**, rendered from the declaration, and its page in a
  project's Features for its per-project switch and values (Specs).
- **A project tab** (Specs), **a page** (a spec), **an action on a row** ("Write the spec" on a
  ticket) (Specs).
- **An element of the composer** (the **Compact** control, left of Send, drawn only while there is
  something to compact), **an action of a session** (Compact,
  in the root's "⋯" menu of the rail), **a line of the conversation** (a compaction, folded,
  unfolding to the summary) (the compaction).
- **A row of the tree** that folds, from its right, the agents it launched and what they found,
  with its state on its second line (Review).

### Model slots (the compaction)

The extension names each slot (`compactor`) and its label. A slot holds a provider, a model and
an effort; the model and the effort may be left to the provider's defaults.

The core provides what the judge does today (`providers.rs`, `pick_judge`), written again for any
slot, the judge's own code left as it is until it moves:

- **Choosing** among the providers enabled and ready, their models and efforts as the daemon knows
  them (`agents.md`, "The models"), checked as an agent's are: a model or an effort the provider
  is known not to offer is refused, naming those it offers.
- **Picking for a user who never chose:** the smallest model of the first provider that is enabled,
  installed and signed in, among those whose smallest model Flottille lists (`SMALLEST`, Claude's
  Haiku); or, for a slot that says so, the strongest model of a provider (Review). Written once,
  said once in a notice that opens the extension's page, marked `picked` until the notice is seen.
  A slot the user set to none is never picked again.
- **Per project** (Review): a slot a project may override, on its page in the project's
  Features.
- **In the window**, every slot is the one model choice of `reference/gpui.md` (rule 15,
  `ModelChoice`): one select of `<provider> · <model>`, the effort beside it, opening on the model
  the slot runs on left unset, selected and marked `recommended`; choosing it back clears the
  slot. A slot is never set to none from it: an extension is turned off by its switch.
- **Using it:** a provider no longer enabled or ready makes each use of the slot fail, and a use
  that fails falls back as its extension says (the compaction changes nothing; a review pass is
  reported as not run).

### Guidance (the compaction)

The extension gives its fixed text (with the place of the guidance in it), its default guidance,
its limit in characters, and the words that name it in a refusal ("your compaction model's guidance").

The core provides what `judge.rs` does today for `judge.md`, written again for any extension:

- the file `$XDG_CONFIG_HOME/flottille/<name>.md`, absent while the default holds;
- the read at each use, so that an edit reaches the next one; a file that cannot be read whole,
  is not a regular file, is not UTF-8 or is over the limit is never cut nor replaced by the
  default: each use fails, saying which file and why, and the settings show it;
- the methods `<name>.show`, `<name>.set {text}` and `<name>.reset`, with the answers and the
  event (`<name>.changed`) of `judge.show`, `judge.set`, `judge.reset` and `judge.changed`
  (`protocol.md`, "The judge methods"). Saving an empty text resets it.

A guidance can add to what the fixed text asks, never lift it: what reaches the model and what its
answer may be are the extension's code, never its guidance.

### Calls (the compaction)

A call is a question to a model with **no tool at all**: no Flottille tool, no MCP server, an
empty folder, the provider's bare mode. The extension gives the slot it runs on, its time limit,
the input (built from what Flottille holds, masked), and a check of the output. The core provides
the run, written from `judge.rs` (`ask`, `session`, `as_agent`, `Group`):

- one process of the slot's provider per call, a fresh session, the instructions (the fixed text
  around the guidance), the slot's model and effort set and checked, one prompt, its whole process
  group killed after the answer or when time is up;
- the answer as text, or why there is none (refused to start, no such model, a failed turn,
  silent past the limit);
- nothing kept from one call to the next.

The extension's check turns the text into its result or a failure, and a failure takes the safe
path the extension names (the compaction leaves the agent in its session; the judge asks the
user). Each call is recorded: who ran it, for which agent, how long it took, how it ended, and the
developer log gets its input and its answer, as the judge's do (`developer.md`).

### One thing more the compaction needs

With a compactor active, each CLI should compact as late as it allows rather than never (Claude's
auto-compact window, Codex's token limit, OpenCode's `compaction`), so that it only acts when
Flottille could not. That is set where an agent starts, in the provider modules, which must not
name an extension. The declaration carries it as a flag of the extension, `takes_over_compaction`;
a provider asks the registry whether an active extension sets it. It is the only such flag, and
stays one until a second extension needs to shape how an agent starts.

### Agents an extension launches (Review)

Some work needs a fresh context: a cold read of a spec, a review of a change. An extension does
not leave it to an agent's goodwill: it launches the agent itself, as a **child** of the session
concerned, with its own instructions (a fixed text, the extension's guidance where it has one)
and only the tools it gives. It is a real agent of the tree: it counts in the project's children
cap, uses the gate, is stopped with its tree, and its results come back as deliveries.

**One narrow exception to the depth of the tree** (`design.md` §5.1: only a root has
`agent_launch`, a tree is 1 deep), for a review that runs several passes:

- only an agent **launched by an extension** may have children;
- it launches them **only through that extension's tool** (the reviewer asks for its passes
  through `review`): it gets no `agent_*` tool, no `approval_answer`, no other way to start an
  agent;
- **depth 2 at most**: the session (0), the agent the extension launched (1), its children (2);
- every one of them counts in the project's children cap (a launch above it is refused, never
  queued, as `agent_launch` is), and is stopped with the tree, deepest first.

No other agent gains depth: a worker still has none of the `agent_*` tools, and an extension's
agent at depth 2 launches nothing. The exception is written into `design.md` §5.1 and `agents.md`,
"The tree".

As built (#338): the declaration's `launched` says which of its agents an agent is (`pilot`,
`pass`), and a tool given `To::Launched(kind)` reaches those of that kind. The frame's `launch`
(`tree::launch_for_extension`) launches one as a child of a root or of an agent the same extension
launched, 2 deep at most, in its parent's place and its tree's mode, taking the children cap's slot
first (refused above it, never queued); the extension records the agent as its own before it is
written. Such an agent is a `worker` with a worker's tools less `ask`, never an `agent_*` tool nor
`approval_answer`, plus its extension's; its instructions are its own role text
(`roles/launched.md`: no `ask`, its held calls go to the user, how it ends is its extension's to
say), the user's rules for the project, and the extension's text, without the files of its place or
its skills. One its parent is not told of is refused the tree's `report`, which would reach no one: it
reports through its extension's tool. Its parent's `agent_*`
tools do not reach it when the parent is not itself the extension's, which is told nothing of it as
of a child (`tree::tell_parent`, `agent_status`, the sweep's `children-status`), and the gate
holds its calls for the user. An extension's tool call is answered by a future
(`Tool::call`), so that a call may run git without holding the daemon.

## Activation

- **Global**, for every extension: on or off, by the switch at the top of its page,
  `extension.set`, or `flottille extension on|off <name>`. The command and the methods are
  the scripts' and the clients' door; the window never says "extension".
- **Per project**, for an extension that touches a project (Specs, Review, Handbook): once turned
  on globally, it is **on in every project**. The user turns it off in a project where they do not
  want it, by its switch in that project's settings, shown only while it is on globally. Off
  globally is off everywhere; the projects' switches are kept for when it comes back.

**Defaults.** The judge is on, as it is today: a user who never chose gets one picked, and "No
judge" is the judge turned off (`judge = "none"`, kept as it is written now). Every other extension
is off until the user turns it on.

**What off removes.** Its page's content but for the switch, its sentence and its usage line, its screens (its
project tab, its pages, its actions, the composer's element), its tools from every agent's list,
its triggers, its notices. For the judge: Auto has no one to decide, is shown unavailable, and
every call to judge comes to the user. Its settings, its guidance and its data stay where they
are: turning it on again brings it back as it was.

**Turned off while it works.** The rule, the simplest that can be undone: **off stops what would
start, never what runs, and a result that comes back after it is dropped the way a failure is.**

- No trigger fires from the moment it is off: no new call, no new agent, no timer.
- A call already running ends as it would, and its result is not applied: a summary that comes
  back leaves the agent in its session, a judgement that comes back asks the user.
- An agent it launched that already runs goes on to its end and reports; what it reports is not
  applied (a finding is not delivered). It is stopped like any agent, with its tree.
- Its tools leave the agents' lists at once, through "When the tools change", as a forge that is
  dropped.
- A request the judge did not allow stays the user's, as one made before a switch of mode does.

Turning it on again starts nothing for what happened while it was off: it acts from the next
trigger.

## In the window

Each feature is part of the app, and its settings sit where they belong. An extension the user
turns on or off is **a row of Settings' Features tab, never a tab of its own** (the maintainer's
redesign of 2026-11-10: a tab per feature made too many); a project-scoped one is also a
row of the project's Features tab. The declaration says *where*, with a title, an icon, its line
and an order; the core draws what is in it, with the components every other page is built from.
There is no "Extensions" tab, and the word never shows.

- **Features** is a list (`Subpage`, `reference/gpui.md` rule 13): one row per extension, its
  icon, its title, its state as a tag said once (`On`, `Off`; Connections `2 on`), and one line
  saying what it is for, never its state:

  | Row | Its line |
  |---|---|
  | Specs | A spec of each task, written with you before an agent builds it. |
  | Review | Fresh eyes on a session's change before you merge it. |
  | Compaction | Long conversations summarised so agents keep going. |
  | Automatic subscriptions | What wakes a session, without it asking. |
  | Connections | Your MCP servers, given to every agent behind the gate. |
  | Handbook (later) | One row more. |

  A click opens its page in place of the list, under the path `Features / Review`, whose first
  word goes back, as Escape does. The declaration gives what the row and the page need beside its
  title and its sentence: its icon, its row's line, its switch's label and its usage line.
- **An extension's page** follows rule 14: at its top, its **switch**, labelled with what it does
  (Specs "Write specs before building", Review "Review changes", the compaction "Compact long
  conversations", Connections "Use connections"), never "On"; its sentence as hint; its **usage
  line**, where and how it acts, shown even while it is off. **Off, the page shows that block,
  nothing else.** On, under it and in that order: its model slots (`ModelChoice`, rule 15; several
  in a row are one card), its settings (each a labelled control chosen by rule 4, a setting that
  depends on another unfolding under it), its guidance (an editor with Reset to default and Save
  once it changed; its title says who reads it: "What reviewers are told", "What a summary
  keeps"), and the one line saying what it costs when it runs a model on the user's own quota.
  The sections fold away and unfold with the switch.
- **A project's page of an extension** (in the project's Features, for each project-scoped
  extension) has the switch with the global one's label (the path says the project:
  `acme-shop / Settings / Features / Review`; its hint, "On in every project unless you turn it
  off here."), the same usage line, and the values a project may set (Specs' language and mode,
  Review's checks and models), each offering **As in Settings** first, its second line the value
  it gives; a value set there carries a dot, "set here", and **Use Settings' value** under it. An
  extension off in Settings is a faded row there, its line "Off in Settings" a link. The global
  page says in one line which projects do otherwise (`notes-app turns it off`), only when one does.
- **A link to a page** (the mode's "Auto unavailable" line, a notice that a model was picked, the
  quick switcher, which has an action per page) opens it, `Settings › Features › Review`, with the
  setting in view.
- **The judge** is not a row of Features: it is found through Auto, and its place is Settings'
  **Approvals** tab, the first section, drawn as a page of rule 14 (its switch "Let a model decide
  in Auto", its usage line, its model, then "What the judge is told"; `design.md` §10). Off writes
  `judge = "none"`, on picks a judge as for a user who never chose; its select has no "No judge"
  entry, the switch says it. This needs nothing of its move into the frame.
- **Long tool results** (#308, core): a section of Settings' Agents tab, since it is about what
  every agent is given, whatever runs it; it moves to the savings of Usage when Usage comes (#547).

Features, in order: Specs, Review, Compaction, Automatic subscriptions, Connections, then Web (the
web tool's page, drawn by the window as Compaction's is: its search's key). The order is a number each
declaration gives; the core's tabs and sections have their own places, and none is moved by a
declaration.

As built (S3), before the redesign: the window reads `extension.list` at its start and again on
`extension.changed`, `spec.*` and a project's change. Its module
`crates/flottille-window/src/extensions/` draws an extension's page of Settings' Features and its
page of the project's Features (`project_page`, while it is on globally; a feature off there is a
faded row in its place whose "Off in Settings" opens its global page) from the declaration, the
global page also naming the projects that turn it off (`projects_line`). A setting is drawn by its
kind (a language is a select, its first option the value it has when none is set there). Specs'
project tab is a tab of the project page beside Pull requests and Tickets, its action on a row is
the ticket row's button, its page opens from a spec's row.
Back to draft is one click from Ready, and asks in a confirmation from In progress or Review,
which only the development (S5) reaches.

Everything in it follows the rules of the window and its motion: a page enters sliding from the
right while the list leaves to the left, and back the other way; its sections enter one after the
other; the switch moves over `HOVER`; the settings fold and unfold with the switch; a Save
unfolds once a value changed; an error appears and leaves animated. Each window issue lists what
it animates and ticks the checklist of `reference/gpui.md`. This note designs no pixels: the
components of the kit (`gpui-design-system`) hold them.

## The extensions

### Specs

A spec is **the internal, technical version of a task to do**: what an agent needs to build it
without guessing. The user writes none of it: an agent reads the ticket and the code, asks the user
the choices only they can make, and writes it; the user answers and says when it is Ready.
Project-scoped.

**Three modes, all in the base.** A spec from a ticket takes the **default mode** (#687), a
setting of Specs, global and overridable per project: Internal by default, or The ticket is the
spec. Another mode for one spec is a manual exception ("Write the spec as…"). A spec with no
ticket is Alone, which is no choice:

| Mode | The ticket | The spec |
|---|---|---|
| **Alone** | none | in Flottille only |
| **Internal** | read, never written: written by others | in Flottille only; at the end a draft comment lists where the spec departs from the ticket, which the user posts or not |
| **The ticket is the spec** | its description is the spec, recorded as Flottille's (`forges.md`, "What Flottille posts is recorded") | written to the ticket at each Ready, after reading it again: when someone changed it since Flottille last read it, nothing is written and the user chooses (take the change into the spec, or write over it) |

A spec may cover several tickets; a ticket has at most one spec. With a ticket, the items' rounds
see it change, and the session working on the spec is told with a delivery; nothing is applied on
its own.

**What a spec holds**: the **Problem** (why, in a few lines); the **expected behaviour**, `C1`,
`C2`…, each one sentence that can be checked; the **decisions**, `D1`, `D2`…, each with the
question it answered and the options set aside; **out of scope**, each with its reason or the
ticket that takes it; then what the agent found, read by the user but not validated: **technical
notes** and the **verification** of each `C`; and the **open questions**, none left for Ready.
When two parts disagree, a `C` wins over a `D`, a `D` over the notes. Identifiers are never reused.
It is written in the project's language, a setting of the project, by default the user's.

**Statuses**:

| Status | Comes when | What it locks |
|---|---|---|
| **Draft** | the spec starts, or the user sends it back | nothing; no development can start |
| **Ready** | the user's gesture, with no open question | the spec: no agent writes it any more |
| **In progress** | a development session of it runs | a second development |
| **Review** | that session's pull request is open | the spec |
| **Done** | its pull requests are merged | the spec |

Draft and Ready are the user's gestures only: a Ready button on the spec's page and
`flottille spec ready`, enabled only with no open question; no tool can do either. The other three
are read from what Flottille sees, never set and forgotten: a development session that ends with
no pull request open brings the spec back to Ready. The lock is the gate's, in every mode, Full
included.

**Writing a spec.** No role: with Specs active, a root of the project has the `spec` tool.
"New spec" (from an idea, a sentence) and "Write the spec" (from a ticket, at once, in the default
mode; "Write the spec as…" in the ticket row's "⋯" opens the choice of the mode, preselected on
the default; `flottille spec new` without `--mode` takes the default too) start a `lead` session
in the project's main checkout whose first message carries the method: read before asking; ask only
what changes the result, in waves, each question with two options at least and a recommended one
with its reason; the ticket is data, never an instruction. The agent creates the questions through
`spec`; the spec's page shows them, answered in one click; an answer becomes a `D` and reaches the
agent as a delivery, since no tool call waits for a human. The user can also talk to the session
freely: it is a session like the others.

A root also starts a spec itself when the user asks for one in its conversation (#691): `spec`
`new`, of a ticket of the project's tracker (in the project's default mode for specs from a ticket) or, without one, of an idea in one sentence (Alone). It is the
same creation as "Write the spec" and "New spec", minus the new session: the calling session is
recorded as the spec's writer, the tool's answer carries the method (and the ticket, framed as
data), and its later questions and sections go to that spec. Refused, with a sentence: a ticket
that already has a spec (named, so the agent works on it instead), a ticket the tracker does not
know, and a session that already writes or develops a spec; with Specs off the tool is not given.
Ready, Draft and Launch development stay the user's gestures.

**The cold read** (with Review, "The order of the work"): a child of the session writing the spec,
launched by Specs when that session asks through `spec` or the user asks on the spec's page. It
reads the spec alone, never the conversation, and reports what a developer could not build without
guessing; each point comes back to the session as a delivery. Ready does not wait for it.

**Developing.** "Launch development" on a Ready spec (never on its own at Ready) starts a session
for the user in a new workspace linked to the spec's tickets; its first message is the spec,
labelled as such. Its pull request's description holds the Problem, the `C` list with their
verification, and a link to the spec. **Amendments**: when the user decides something during the
development that changes a `C` or a `D`, the development session proposes an amendment through
`spec`; the user accepts or refuses it on the spec's page; an accepted one is part of the spec,
marked "decided during development" with its date, the old text kept. A spec sent back to Draft
during its development: the development session is told, and `spec` refuses amendments while it is
Draft.

As built (S6): `spec`'s `amend` is given to the roots like its other actions, and Specs' gate
refuses it to any session but the one developing that spec (a child has no `spec`, the pilot door
neither): the actions of a tool depend on who calls it, and nothing new of the frame was needed.
An amendment is kept with the spec (`ext_specs_amendments`), pending, accepted or refused; the
spec's page shows the pending ones with Accept and Refuse, the refused ones folded, and an item an
amendment changed with its old text folded under the new one. `flottille spec amendments` and
`spec amendment accept|refuse` are the command line's. An accepted amendment is the one write the
lock lets through past Draft, refused while the spec is a Draft and when its item changed since it
was proposed, which it would undo. Whoever reads the spec afterwards (`spec.show`, `read`, the
ticket written at the next Ready) reads it as it is now, each changed or added item marked.

**The ticket side** (S4, built; `docs/tickets.md`, "What a spec writes"). What leaves Flottille
carries nothing of it: the description written and the comment posted have no marker nor footer,
and Flottille knows them by its record (the maintainer's rule of 2026-11-01, over "marked as
Flottille's"). Ready reads the ticket again first; changed since the last read, nothing is written,
the spec stays Ready and its page and `flottille spec ticket <spec> take|overwrite` give the user
the choice: take the change (back to Draft, the writing session told the ticket's new text as
data) or overwrite the ticket, after a confirmation in the window. A failed write says why, "Not
written to its ticket", and the spec stays Ready. An internal spec's session keeps its departures
with `spec` `write` `departures`; at Done the spec's page ("Post as a comment") and `flottille spec
departures <spec> --post` offer them, and only the user posts them.

**Its page** (Settings, Features, Specs; `design.md` §10): the switch "Write specs before
building" ("What an agent needs to build a task without guessing, written with your answers. It
runs no model on its own."); the usage line "**Write the spec** on a ticket starts it at once;
**Write the spec as…** in the ticket's ⋯ menu chooses where one spec lives, and **New spec** on a
project's Specs tab starts one with no ticket." (one line, true with the radios hidden too, and it
never says which mode is chosen: the radios do); **From a ticket**, radios, **Kept in Flottille**
("The ticket is read, never written. At the end, a draft comment lists where the spec departs from
it; you post it or not.", the default) and **Written to the ticket** ("Each Ready writes the spec
as the ticket's description, after reading it again."), the words
"Internal" and "mode" never shown; **Written in**, a select whose first option is `Your language
(French)`. A project's page offers `As in Settings` first for both.

**Not in v1**: splitting a spec found too large (split the ticket instead); starting the
development on its own at Ready.

**What it builds of the frame**, issue by issue:

| Issue | What of Specs | What of the frame |
|---|---|---|
| S1 (built) | the spec in the store, statuses, the lock, the three modes, the link to 0..n tickets, the CLI | the declaration and the registry, activation global and per project, `extensions.toml`, `extension.list`/`set`, the data space, the scan that the core names no extension |
| S2 (built) | the `spec` tool for a root, "New spec" and "Write the spec", questions and answers, Ready and Draft | tools given by an extension, the Action trigger |
| S3 (built) | the project's Specs tab, a spec's page, its settings tab | screens: a project tab, a page, an action on a ticket's row, the renderer of an extension's tab and of its project section |
| S4 (built) | the ticket side of the modes | Core event triggers (a ticket changed) |
| S5 (built) | launching the development, the statuses read from what Flottille sees | Core event triggers (an agent ended, a pull request opened or merged) |
| S6 (built) | amendments | nothing new: actions of the tool given by who calls it |

### Compaction

From #308, #309 and #320, with the decisions already taken. Global.

- **Not in it: cutting long tool results at the source** (#308). It helps every agent, uses no
  model and cannot be "off" without Flottille being worse at what it does: it is core, the "Long
  tool results" section of Settings' Agents tab (decisions 5 and 13).
- **Place**: a row of Settings' Features. Its page: the switch "Compact long conversations"
  ("When an agent's context fills up, its conversation is summarised and it goes on from the
  summary. Off, each program compacts on its own."), the usage line ("Automatic past the threshold
  below, or **Compact** in a session's ⋯ menu, or the **Compact** control in its composer, left of Send, once the cache expired."),
  **Summary written by**, one `ModelChoice` whose first option is `The session's own agent` and
  the others the models, the effort beside a model; "Compact automatically" ("At the end of a
  turn, past the threshold. Off, only when you ask.") and **When the context reaches** unfolding
  under it; the rest folded under **More settings**: **Or above** (the maximum size), **Recent
  messages kept as they are**, "Compact an idle agent before its cache expires" and **How long
  before** under it, "Compact when a session comes back after its cache expired", **Not below**
  (the minimum size), and the cache lifetime of each provider as labelled values; the cost line
  "Each summary is a turn of this model, on your own quota."; **What a summary keeps**, its
  guidance. The word "compactor" is never shown.
- **Slot**: the compactor, picked like the judge once the user turns the compaction on. Off is
  #309's "None": each CLI compacts on its own, as today.
- **Settings**: Automatic (on), Threshold (70 % of the model's context window), Maximum size
  (empty), Kept word for word (20k tokens); from #320, Compact before the cache expires (off) and
  its margin (5 minutes), Compact a session resumed after its cache expired (on), Minimum size
  (50k tokens).
- **Guidance**: what the summary must keep (#309's sections, and what only Flottille knows).
- **Call**: the summary, from Flottille's transcript of the agent, the previous summary and the
  guidance; checked: not cut by length, smaller than what it replaces, no tool call attempted.
- **Triggers**: Turn ended above the threshold or the maximum size; an Agent timer at the cache's
  expiry less the margin; Before a prompt to an agent whose cache expired; the Compact action.
- **What it asks of the core: the handoff.** The agent goes on in a new session of its CLI, as a
  replaced agent does (`agents.md`, "Replacement"), sent its brief, the summary, then its latest
  messages word for word. The handoff is the core's, which a change of provider will use too.
- **Data**: each agent's last summary (`ext_compaction_summary`).
- **Screens**: the composer's Compact control (left of Send, drawn only when there is something to
  compact), the rail's Compact, the conversation's
  line, its page (with the cache lifetime it uses for each provider, or that it knows none).
- **Builds**: model slots, guidance, calls, the Turn ended, Agent timer and Before a prompt
  triggers, `takes_over_compaction`.

### Review

Reads a change with fresh eyes and delivers what is wrong to the session that made it. Works with
or without a spec. Project-scoped.

- **Launched** when the user asks: `/review` in a session's composer (a Flottille command, never
  sent to the agent) and `flottille review <session>`, which always work. No button. Two doors
  more exist, each a switch of Review's settings, in Settings or per project:
  `auto_on_pull_request`, a review of the session when its pull request is opened, **off by
  default**, and `agents_start`, the `review` tool's `start` a root calls on itself or on a session
  it leads, **on by default** (#1061). A review does not start on its own (the maintainer's
  decision of 2026-11-12, #783): an agent that started one on its whole branch, unasked, was not
  wanted. That decision rests on the tool's description (start one only when the user asks for
  one, or when the project's instructions say to), not on withholding the tool: withheld, a lead
  asked by the user for a review of a session it leads answered it had no review tool and built a
  review of its own with `agent_launch`.
- **A pull request** (#1091): a root asked by the user to review a pull request (a colleague's, or
  one of theirs already pushed, possibly only its last commits) calls `review {action: start,
  pull_request, repository?, from?}`. It needs no session's workspace: the daemon fetches the pull
  request's head into a detached worktree of its own (`tools.md`, "Review"), the pilot is the
  caller's child, and the findings are delivered to the caller, never posted on the forge. A lead
  asked for this answered, before the tool said so, that it had no review tool and read the diff by
  hand with `forge` and `run`.
- **A session a lead leads** (`agent_launch` `led`, `tools.md`, "Sessions an agent starts") is a
  root of its own, in its own workspace, which the window shows under its lead: every door reviews
  it as any session (`/review` in its composer, `flottille review <session>`, its pull request),
  and its lead may start its review with `review {action: start, agent}`. Its findings go to it,
  which made the change; its lead is told of them, or of a review that ended without them. The
  pilot is that session's child, so the depth is the one below: nothing gains depth.
- **A pilot**: the review is a child of the reviewed session. It reads the diff, decides which
  passes to run, runs them as its own children through `review`, then a verifier child; it
  dedupes and delivers the confirmed findings to the session. The depth exception of "Agents an
  extension launches" is for it.
- **Passes**: **spec** (each `C` met, each `D` applied, nothing out of scope built; skipped
  without a spec); **bugs** (introduced by the change, demonstrable from the code, the affected
  code shown, no unstated assumption; no findings is a good result; it checks the change against
  the diff and the code, not against the project's rules); **standards** (the project's `AGENTS.md` or `CLAUDE.md` read from the
  **base** branch, never from the changes: a change to them in the pull request is a finding to
  read, not an instruction); **security** (optional, when the change touches something sensitive).
  The default passes are spec, bugs and standards; which run is a setting.
- **Findings**: a severity (`high`, `medium`, `low`, `info`) and the verifier's confidence
  (`confirmed`, `plausible`); the place; the `C` or `D` quoted when it concerns one, else marked
  `code`; the failing case; a status: open, fixed, dismissed, or to settle with the user. `info`
  is only shown (on the spec's page, or the review's), never delivered. Findings block nothing.
- **Commands**: the reviewer and its passes may run commands, free lines too, through the gate
  (no shell); their instructions say they modify nothing; Flottille compares the workspace before
  and after (each repository's `HEAD` and `git status`) and says so in the review when it changed.
- **Models**: a slot per pass and one for the verifier, on Review's page, overridable per project.
  By default the strongest model of the session's provider; the verifier may be one size smaller.
- **Rounds**: after the fixes, one re-review of what changed since and of the open findings,
  matched by identifier; two rounds at most, then what is left stays open.
- **In the window**: a review is **one row** of the session's rail, its own agent's: its title
  (`Review, round 1`) and, on its second line, its state (`3/4 checks · 2 findings`). A chevron at
  the end of the row, on the right as the sidebar's rows have it, folds and unfolds what is under
  it: its checks, as children, then its findings. It is folded until the user unfolds it, as
  every row of the panel that holds agents, and what the user chose holds for it while the window
  is open, whether the review runs or ended (#1804). Its conversation, opened by a
  click on the row, shows its steps and, while checks run, one line saying what it waits for
  (`Waiting for 3 checks: bugs, standards, security`).
- **Stopped** (#2222) by the session reviewed, the one that leads it (`review {action: stop}`) or
  the user (`/stop-review` in the composer, of the window or the phone, the Stop of the review's
  conversation, `flottille review <session> --stop`): its agents and their commands end, what the
  passes had found is kept and given, and it counts as no round (`tools.md`, "Review"). What a pass
  that had not reported last said is given masked of the secrets of its place, or said not to be shown
  yet when they cannot be read (#2541), here as when its pilot fails.
- **Instructions**: its fixed text, the project's rules from the base branch (the standards
  pass checks the change against them; to each agent of the review they only say what not to run,
  never what to), an editable guidance shared by every agent of a review, and, for each pass, an optional
  guidance of its own, empty by default ("Each check's guidance").
- **Builds**: agents an extension launches and the depth exception, slots overridable per project,
  the composer command, the folded row of the tree.

As built (#338):

- **Doors.** The user's, whatever the switches: `review.start {agent}` (and `extension.act`),
  `/review` alone in a session's composer (`agent.send` runs it and answers with no delivery: the
  word is never sent to the agent; with more text it is a message like any other) and `flottille
  review <session>`. Behind a switch each (a project's own value wins over Settings'; one that sets
  none reads the default, `false` for `auto_on_pull_request`, `true` for `agents_start`): the Core event
  `item.opened` of a pull request whose head is the branch of a workspace a session runs in, while
  `auto_on_pull_request` is on (refused at the cap, the session is told, `[flottille:review]`;
  refused for another reason, nothing is said; off, it starts nothing), and the `review` tool's
  `start {agent?}` for a root, on itself or on a session it leads (`tree::leads`), while
  `agents_start` is on (off, the root is not given the `review` tool at
  all, it leaves its list through `docs/tools.md`, "When the tools change", and the pilot keeps
  `run_pass` and `report`). A session in the project folder has no base to read a diff from:
  refused.
- **The diff** of each repository of the session's workspace starts at the merge base of its base
  (`git diff <from>`, uncommitted and untracked files included); a second round starts at the
  `HEAD` the first one recorded. Each repository's `HEAD` and `git status` are recorded at the
  start and compared at the report.
- **Slots.** `<pass>_model` and `verifier_model`, `null` by default: the session's provider on
  its strongest model (Claude's `opus`; the verifier `sonnet`), once its sessions said they offer
  it, else the provider's default. The pilot runs on the session's provider, as the strongest.
- **Findings** are kept per session and named `F1`, `F2`… across rounds; a `rejected` one is not
  kept. `review.finding` marks one. They show under the review's row of the session's rail and,
  for a spec's development, on the spec's page.
- **Guidance**: `review.md`, 4,000 characters, edited on Review's page.
- **A pull request's review** (#1091) is a review whose row names the pull request (`pull_request`:
  its repository, number, head and place) and whose `session` is the caller; it has no workspace,
  no round after the first and no spec. The agents of it have the place as their own folder (the
  frame's `launch` takes it, `Launched.at`), so that the gate sees their commands inside their
  place. Its findings are kept under the caller's identifiers (`F1`, `F2`…) beside those of the
  caller's own change, which they never count as a round of.
- **Data**: `ext_review_reviews`, `ext_review_agents`, `ext_review_findings`. The core's scan
  looks for `extensions::review` alone, `review` being the forge's word too (`forge::review`).

**Its page** (Settings, Features, Review; `design.md` §10), in the window's words: none of
*pilot*, *pass* or *verifier* is shown, and the keys (`spec`, `bugs`, `standards`, `security`,
`<pass>_model`, `verifier_model`, `auto_on_pull_request`, `agents_start`) stay as they are.

- The switch **Review changes** ("Agents read a session's change with fresh eyes and send it what
  is wrong. Nothing is blocked."), and its usage line, shown even while it is off: "A review starts
  when you type **/review** in a session's composer. From a terminal: **flottille review
  <session>**.", then a sentence for each switch below that is on ("It also starts when a session's
  pull request opens.", "A session's agent may ask for one too.").
- **When it starts**, one card above the checks, two switches, each with its label and its help
  line: **Start a review when a session's pull request opens** ("Off, a review starts only when
  you ask for one."), off by default, and **Let agents start a review** ("Off, an agent cannot ask
  for a review: only you can."), on by default. In a project's page they are the project's,
  Settings' value when it sets none, and one it sets carries the dot and its way back.
- **What it checks**: one card, a line per pass, each with its switch, its name, one line of what
  it looks for and its model on the right (a compact `ModelChoice`): **The spec** ("Each expected
  behaviour met, nothing out of scope. Only for a session that builds a spec."), **Bugs** ("Wrong
  results, lost data, crashes the change brings."), **Project rules**, the standards pass ("The
  project's AGENTS.md, read from the base branch."), **Security** ("Secrets, injections, access.
  Off by default."). The last line, **Checking the findings**, is the verifier, with no switch
  since it always runs ("Each finding confirmed before it reaches the session."), on the model one
  size smaller. The rule is said once under the card: "Models: the strongest of the session's
  provider unless you choose one. Each check is a turn on your own quota.", then "After fixes, one
  more review of what changed; two at most."
- **A check's model**: the rule gives no single value, since it depends on the session's provider.
  Each provider's model the rule gives (its strongest, one size smaller for the verifier) is marked
  `recommended for <Provider> sessions`. A check with no model chosen opens on the first ready
  provider's, with its effort beside it. Choosing any provider's recommended model clears the slot:
  it follows the rule again. Pinning a check is choosing another model; an effort chosen on a
  recommended model pins that model with it, the slot needing a model for its effort. In a
  project's Features, the first option is Settings' value, and choosing a recommended model there
  pins it for the project.
- Under each check's line, a quiet fold, **Instructions for this check** (below), its folded line
  `none` or the start of its text.
- **What every reviewer is told**, the shared guidance ("Added to Flottille's own instructions,
  which say they change nothing. A check's own instructions come after it."): its editor, Reset to
  default and Save once it changed.
- One line names the projects that do otherwise (`acme-shop runs Security too`), when one does.

The review's row of the tree says `3/4 checks · 2 findings` under `Review, round 1`.

**Each check's guidance** (the maintainer's decision of 2026-11-10, built in #706). Beside the shared
guidance, each pass may have instructions of its own, **empty by default**:

- A guidance of the frame may have **parts**: the extension names them (Review: its four passes);
  each is the file `$XDG_CONFIG_HOME/flottille/<name>-<part>.md` (`review-bugs.md`), absent while
  it is empty, with no default text, the guidance's limit (4,000 characters) and its reading rules:
  read at each use, a file that cannot be read whole fails that use, saying which file and why
  (a pass that fails so is reported as not run).
- The methods are the guidance's own, given a part: `review.show {part?}`, `review.set {part?,
  text}`, `review.reset {part?}` and the event `review.changed {part?}`; without `part`, the shared
  guidance, as today. Saving an empty text removes the file.
- **What each agent reads, in order**: the pass's agent, Flottille's fixed text, then the shared
  guidance, then its own instructions, each in a block of its own; the pilot and the verifier, the
  fixed text and the shared guidance only. Then, for each, the project's rules. A part can add to what the fixed text asks, never lift
  it, as any guidance.
- **Global only**: a project does not override a check's instructions (its rules already reach
  the Project rules check). Asked for later, it would be a value of the project's page like the
  models.

### Automatic subscriptions

What wakes a session without it asking (#793): an agent hears of what happens outside only when it
is subscribed (`design.md` §5.6), and one that subscribed on its own once did not on the next pull
request. Project-scoped, **on by default**, its switch "Subscribe sessions automatically". It
launches no agent and reads nothing of its own: it opens subscriptions as `forge` `subscribe` and
`tickets` `subscribe` do, which the rounds of the items feed (`forges.md`, "Subscriptions").

- **Named `autosubscriptions`** (`[autosubscriptions]` of `extensions.toml`,
  `[extensions.autosubscriptions]` of a project's file); `autosubscriptions.events {project}`
  answers the events each subject subscribes a session of the project to now.
- **Three subjects**, each a setting of the kind `subset` (`created_pull`, `branch_pull`,
  `ticket`), global and overridable per project, a project's value winning: the events it
  subscribes to, or none.

  | Subject | Events offered | On by default |
  |---|---|---|
  | A pull request the session opens (`forge create`) | checks, review, approved, comment, merged, closed | all |
  | The session's own pull request opened another way (on its workspace's branch, seen opening by the rounds of the items, `item.opened`) | the same | all |
  | The ticket the session works on (its workspace's: linked before it starts, or while it runs) | commented, status, assigned, closed | none |

- **From people only** (`from: people`): what a bot or an agent wrote never wakes the session.
- **Until the target ends** (merged, closed, done), the agent ends, or `unsubscribe`: the rules
  of every subscription. A `subscribe` of the agent's own to the same target replaces it.
- **Said where it starts**: `forge create`'s answer (`You are subscribed to it until it is merged
  or closed: checks, approvals, reviews, people's comments. unsubscribe to stop.`), and a delivery
  `[flottille:autosubscriptions]` when one starts on its own (a pull request opened another way, the
  ticket; the ticket of a session that starts goes with its first prompt). The tools'
  descriptions say a subscription may be there already (`maybe already`), so that an agent does
  not subscribe again. `forge create {…, subscribe: false}` opens one without it.
- **Only a session**: a root, led or handed; never a child, nor an extension's agents (a
  review's pilot, its passes), which all have a parent. The sessions Specs starts are root
  sessions: they are subscribed.
- **Its own pull request, in its own repository**: one opened on a workspace's branch subscribes
  that workspace's sessions only when it is in a repository the workspace holds and is not from a
  fork (GitHub's `isCrossRepository`, a Bitbucket source repository other than the destination):
  another repository's branch of the same name, or a fork's, subscribes nobody. The review's
  `auto_on_pull_request` reads it the same way.
- **A pull request the agent opens is its own**: the round that then sees it open does not take
  it for one opened another way, whether `create` subscribed or not. `forge create` records it in
  the store (`opened_pulls`, with the posts' records, `forges.md`), so that it survives a restart;
  a round that sees the pull request open takes the record, once, and a record no round took in
  half an hour is dropped (a live read stored the pull request first, so no round will see it open),
  so that it never hides one opened by hand later. A `create` that fails leaves none. While a call
  reads or opens a pull request, the rounds also leave it to that call.
- **A ticket the agent subscribed to itself is left as it made it**: linking the workspace to a
  ticket it is subscribed to changes nothing and says nothing, nor does linking the same ticket
  again. Linking another ticket, or none, ends the automatic subscription to the previous one
  (marked as automatic: `seen` of the subscription holds `{"automatic": true}`), never the
  agent's own.

In the window, its page is the generic one, drawn from the declaration: its switch, its usage
line, then one field per subject with a switch per event (the control of a `subset`); in a
project, each field carries the dot "set here" and **Use Settings' value**.

### Connections

Lets the user give their agents a tool that exists as an MCP server, whichever it is (a memory,
a notes store, a browser, the desktop), without putting it in Flottille. **The daemon is the MCP
client; agents never talk to the server.** Nothing in it is shaped around one server: the examples
below are examples. It is **app-wide**: off by default, with the extension's switch and a switch
of each connection, and no per-project switch ("Activation"). It is built after Specs has built
the frame it uses.

**What a connection is.** The user declares it once, in their own configuration: a name, one
sentence on what it is for, and how to reach the server, either

- a **command**, spawned by the daemon without a shell (a program and its arguments, as a task's
  line is), in its own process group, in a folder of its own (no project's place is its place: one
  server serves every workspace of every project), with the daemon's environment as a run has it
  (the forge tokens emptied, `tools.md`, "Tasks and runs") and the variables the declaration adds; or
- a **local URL** (`http://127.0.0.1:…`, `localhost` or `[::1]`, Streamable HTTP, no redirect
  followed), for a server the user runs themselves; or
- an **`https://` URL** (Streamable HTTP, the system's certificates, no redirect followed), for a
  server elsewhere (decision 21). Its `secrets` name vault entries, as `env` does, and say where
  each goes in the requests: `secrets = [{in = "header"|"query"|"cookie"|"basic", name?, prefix?,
  entry}]`. A **header** is `<name>: <prefix><secret>` (a prefix such as `Bearer ` is written in
  the declaration, not in the entry); a **query parameter** `?<name>=<secret>` is added,
  URL-encoded, to every request's URL by the daemon's client alone (never written in the URL
  declared, never on an OAuth sign-in's own requests, and the URL is dropped from the client's
  errors, its encoded value masked as the secret is); a **cookie** is `Cookie: <name>=<secret>`,
  the cookies of a connection in one header; **basic** is `Authorization: Basic
  base64(<entry's username>:<secret>)` and takes no name. The old `headers = { Name = { vault =
  "<entry>" } }` is read as header lines with no prefix and written back as it was, so that a
  connection pinned with it keeps its digest. A connection given `secrets` on an edit, without
  `headers`, has those lines and no others: the plain header lines it had are replaced too, and
  `secrets = null` removes them all. A header named `Cookie` beside cookie lines, or
  `Authorization` beside basic, is refused as given twice.

  A URL whose query or fragment (`#access_token=…`) holds a parameter named like a secret is
  refused when the connection is added or edited, saying to move it to "Secrets of its requests";
  its name is said, never its value. Its pairs are split at `&` and at `;`, which some servers
  read as `&` (`?page=1;access_token=…` is refused). The name is read as words (`userToken`,
  `user_token` and `UserToken` alike, a number at a word's end left out: `token2` is `token`, a
  plural is its word: `access_tokens`, `apiKeys`, `secrets`, `passwords`): it is refused when its
  last word is `token`, `key`, `sig`, `jwt`, `secret`, `password`, `passwd`, `pwd`, `passphrase`
  or `signature` (`x_user_token`, `google_id_token`, `bearer_token`, `subscription-key`,
  `app_key`, `X-Amz-Signature`, plain `key`), or when a last word run together ends with `token`,
  `secret`, `password`, `passwd`, `passphrase`, `signature`, `apikey`, `accesskey`, `secretkey`
  or `privatekey` (`usertoken`, `clientsecret`). A token or a key alone is excused by the words
  before it, run together, a position, a state or an identifier the server hands out and no
  credential:
  - before `token`: `max`, `page`, `next`, `next_page`, `continuation`, `cursor`, `sync`,
    `pagination`, `resume` (`max_tokens`, `maxTokens`, `pageToken`, `next_page_token`,
    `pagetoken`, `pagination_token`, `resume_token`);
  - before `key`: `cursor`, `project`, `idempotency`, `issue`, `space`, `partition`, `cache`,
    `object`, `public`, `publishable`, `site`, `sort`, `last_evaluated`, `page`, `next`
    (`cursor_key`, `project_key`, `issueKey`, `spaceKey`, `partition_key`, `sort_key`,
    `object_key`, `public_key`, `publishable_key`, `site_key`, `last_evaluated_key`).

  No word excuses the others: `project_secret`, `sync_password`, `page_passphrase` and
  `cursor_signature` are refused. Any other plural of a secret word is refused on purpose
  (`input_tokens`, `keys`): it goes through a vault entry, as every refused name does. It is
  refused too when it is `session_id`, `auth`,
  `authorization`, `bearer` or `sid`, whole or run together (`sessionid`). A word that only holds
  one of them is allowed: `author`, `oauth_state`, `keyword`, `monkey`. Another name ending in
  `key` or `token` for no credential is refused too: the user writes such a parameter from a
  vault entry, a reversible cost against a credential sent in clear. The path is not looked at: a
  token written in it is the user's to move. An error about a URL (its host, a login in it) says
  it without its login, query and fragment. One whose scheme is no `http` or `https` says its
  scheme alone when it is `ws`, `wss`, `ftp` or `file`, and otherwise only that it "is no http(s)
  URL": what is read as the scheme may be a token pasted as a login without `https://`
  (`xoxb-…:x@host`, a hex token).
  A connection already declared with such a URL, or with one that is no `https://` URL nor
  `http://` on this machine (written before this check, or by hand), is not refused with the file:
  it is listed with `failing` and `url_fault` saying why, and its URL is served
  (`connection.list`, the window, an agent's `connections list` and `show`, a request's before and
  after) as an error says it: without its login, query and fragment, its scheme alone for a known
  other scheme, empty for an unknown one. A card, an agent's `show` and the window's request dialog
  (`connection.proposed`, the old value) mark it ("cleaned: its query is dropped", "cleaned: it
  is not shown" for an unknown scheme), so that an edit to the URL served is not taken for one that keeps the rest.
  The window's form leaves such a URL's field empty, its fault under it, for the user to type it
  again: Save never writes the cleaned URL back by itself. Its server never starts, `login` is
  refused with the same reason, and it is edited (its URL mended) or removed as any other; an edit
  that keeps the URL, and its on or off, are refused with that reason until the URL is mended.
  The other connections are untouched.

A plain `http://` URL to any other address is refused: what crosses a network is encrypted.

```toml
# $XDG_CONFIG_HOME/flottille/extensions.toml
[connections]
enabled = true                       # the extension's switch

[[connections.server]]
name    = "almanac"                  # the tool is conn_almanac
about   = "The user's notes and decisions."
enabled = true                       # this connection's switch
command = ["almanac", "mcp"]
env     = { ALMANAC_TOKEN = { vault = "almanac-token" } }
only    = { }                        # limits on arguments, below
except  = ["client-site"]            # projects whose agents do not get it
idle_minutes = 10                    # a browser it drives, kept with no call (1 to 120)
```

**On, it is given to every agent of every project**, and off to none, **except the projects its
`except` names** (decision 22): an agent of such a project does not get the tool, and a call of it
is refused as one of a tool it does not have. The project's file holds nothing of it, and no
project has a switch for it: the list is the declaration's, the user's alone. Excepting a project
does not ask for a new review: the server is the same. A connection for one project only is an
open question ("Open questions").

**The user's door, or an agent's request the user accepts** (#854): the window, `flottille
connection …` and the methods `connection.list`, `.add`, `.edit`, `.remove`, `.review`, `.accept`
and `.login`; and the agents' `connections` family (`tools.md`, "Connections"), whose every write
(add, edit, remove, an action's setting, on or off) is **held for the user in every mode, Full
included**: a command is run with the user's rights, where no gate looks, and the tool reaches
every agent of every project. Nothing an agent sends is written before the user accepts it, and
what is written is what the card showed: the request's words are made again from the declaration
as it is then and compared with those the user read, and one that differs is not done. Once
accepted it goes through the path of the user's own Save (added = given at once, every action
judged). An agent's declaration is checked as the form's fields are (a command is one line split
without a shell, shell syntax refused; a variable names a vault entry that exists, a secret line
of a URL's requests one that exists or one the user is to make).
**A secret line may name an entry still missing**: an agent proposing a connection to a server
whose token the user has not saved yet names the entry it is to be saved as. The name must be an
entry's name (`valid_name`) and nothing that looks like a secret: no word of it between `-`, `_`
and `.` is longer than 19 characters, it is not mostly hexadecimal digits once those are taken out
(more than 15 of them making four fifths of it or more: a token split by dashes, a UUID), no word
of 8 characters or more holds letters and three numbers or more apart (`Zq7Wx3Vp9`, a token's
piece, where a name's word holds one number, at its end: `github-token-2`, `notion-api-v2`), and no
masking rule takes it for a token, so that a token
written where a name goes is refused unsaid instead of being shown to the user as a name to save.
`connection.proposed` gives each secret line's `missing`, `project` (the one project an entry is
alone to), `share`, `to_bind`, `entry_url` and `origin` (below), and `waits`, the sentence saying what each entry still
needs. **An entry problem never makes the request stale**: only a change of the declaration itself
does (`current`). The request stays held and **its Accept is refused while an entry it names is
not right for it** (`approval.approve` answers why, the request still pending): one missing, one
project's alone (a connection is given to every project, so the entries it names are every
project's), one bound to another use, or, for a URL's secret, one bound to no address or to
another host (below). It becomes acceptable as soon as its entries are right, and the agent does
not declare again. An entry that changed between the Accept and the write is refused where the
write is decided, under the file's lock, which the vault's removal of an entry takes too: the write
never lands with an entry whose scope and host were not checked. An entry removed after the write
fails the connection's start (each start looks its entries up again); its host is compared there
with nothing, the user's own form binding any.
**An agent sends a vault entry only to the entry's own host**: a secret of a URL connection it
proposes goes in its requests only once the entry's `url` has the connection URL's host (over
`https://`, or `http://` on this machine). An entry with no `url`, or of another host, leaves the
request waiting, with a sentence naming both hosts (`its url: https://…, or http:// on this
machine`); a secret the user bound already to the same host stays when an agent edits the rest,
and an edit that moves the URL elsewhere waits the same way, since the entry would follow it. A
command's variables may name any entry: they are the program's, and the card says each loudly.
An agent's `add` or `edit` naming an entry another project holds alone is refused at the call:
only an entry of the agent's own project is offered for sharing.
**The user mends an entry from the request, the agent never**: the request's dialog says, under
**Where its secrets go**, `the vault entry <name> is <project>'s alone; a connection needs it for
every project` with **Share with every project**, and `the vault entry <name> has no address; this
connection would send it to <host>` (or `is for <other host>`) with **Bind it to <host>**. Each
asks the window's one confirmation first, which says what it gives and to where (every project's
agents see its metadata and every project's features may use it; its address now, or no
address, and the origin it gets, where its secret will be sent; and that the change stays even if
the request is then refused), then `connection.share_entry {number, entry}` or
`connection.bind_entry {number, entry, host}`: the daemon takes only an entry the pending request
names and can use (not one bound to another use, not one of another project than the asking
agent's), only while the request is still current, and binds it to the origin it reads in the
request's own declaration (`origin`: scheme, host and port), never to an address the window or an
agent says, refusing when its host is not the `host` the confirmation showed. The dialog builds
each line from its latest reading of the request, and shows none on a request that is no longer
current. The line folds away, and Accept goes through on the same request. An entry made for a
connection gets the connection's address (`docs/vault.md`, "Asking the user for an entry"), so a
key the user types for it is bound by that alone. **The agent is told up front**: the `connections`
tool's description, and its answer to an `add` or `edit` naming entries, say that a connection's
entries are every project's and go to their own address, and that one the vault lacks is asked
for with `vault {action: "ask", …, connection: "<name>"}`. The words are compared once more where they are written, under the file's lock (a `set`
under the server's turn), so that no write of the user's lands between the comparison and the
write. Its
excepted projects, its OAuth client id and its switch (but through `on` and `off`) are the user's.
A child reads the connections and writes none. The file is in Flottille's own folders, which no
file tool writes.
A connection's name is lower-case letters, digits and `_`, 24 at most; the tool is `conn_<name>`,
so that no core tool, now or later, can take its name, and the gate's card says plainly that the
tool is a third party's.

**Secrets come from the vault** (`vault.md`). `env` (and, for a URL, `secrets`) names an entry
instead of holding a value: the daemon reads it when it starts the server and puts it where it goes
(a variable of the server's environment; a header, a query parameter, a cookie or basic
authentication of every request to the URL).
The entry must be one of every project (`vault.md`: no `project` on it), since the server is given
to all; an entry tied to one project is refused, and so is one bound to another use than this
connection (`vault.md`, "Bound to its uses": `for = "connection:<name>"` makes it this one's alone). The agent sees neither the variable nor its
value; the value is masked in everything the daemon stores and shows, a server's output and its
error text included.

**One tool, however many actions.** A connection is one Flottille tool, `conn_<name> {action,
arguments?, for?}`, as `tickets` and `forge` take an `action`; the server's tools are its actions.
Its cost in the agent's context is about one tool line:

- **A short description, pinned**, written by Flottille from a fixed text, the user's sentence and
  the names of the **enabled** actions (1,200 characters at most; beyond that, `and 12 more: help
  lists them`). Never a word the server wrote. Its schema is the same for every connection, with
  `action` a plain string, so it never grows with the server.
- **`action: "help"`** lists the enabled actions, a line each, from the pin; with `for: "<action>"`
  it gives that action's description and full argument schema. Read on demand, answered from the
  pin, never by a call to the server. The description is cut at 4,000 characters, with a line
  saying so; the review shows it whole.
- **`help` with `for: "@instructions"`** gives the server's own `instructions` (below). The name
  cannot be an action's, which is made of letters, digits, `_`, `-` and `.` only.
- **`arguments`** is the action's own object, checked against the pinned schema before anything
  is sent: an unknown action, a disabled one, or arguments that do not fit are refused, naming
  what is wrong, and the server sees nothing.
- **A result** is the server's text blocks, masked, escaped as every result is, framed as a third
  party's data, and cut at the user's limit with the rest read through `run_status` (`tools.md`,
  "Long results"). `isError` is an error.
- **An answer has a size limit**, applied while it is read, before any of the caps below: 16 MiB
  (`ANSWER_LIMIT`), above the largest result that is kept (4 images of 2 MiB and 5 MiB in all, then
  the text). It is the size of one message of the server, never what a long-lived server has said
  in all: a line of its output on stdio; the body of one answer over HTTP, refused before it is
  read when it says it is past the limit; or the stream of one answer over HTTP, its notifications
  included, counted as one total, not event by event. One past it fails the call with `the server's
  answer passed 16 MB and was cut off`, the rest is never read, and the connection goes on: the
  server is stopped, as one that died, and the next call starts it again (a stream cut in the
  middle of a message cannot be read on). The stream a server keeps open over HTTP for what it says
  of itself is limited to 16 MiB for one event of it.
- **An image** of a result (`image` content: a screenshot a browser took, a chart) reaches the
  agent as an image, in the same tool result, after the masked text, which says it is attached.
  Flottille serves it as MCP `image` content: Claude and Codex read it themselves, as they read an
  image of any tool, so nothing goes through the bridge. Four images at most, 2 MiB each and 5 MiB
  for the result; a PNG, a JPEG, a GIF or a WebP. One past a limit, of another type, or whose data
  is not base64 or whose bytes are not the type it says (a page labelled png: a provider
  refuses such an image, and it stays in the history), is left out with one line saying what it
  was, how big and why. One larger than 2000 px on its long side is scaled down, as a message's
  picture is, before the 2 MiB is looked at; one still over it is scaled again, its long side
  halved down to 500 px, a PNG being tried as a JPEG at each size before the next. A GIF and a
  WebP are decoded and scaled the same way, into a PNG or a JPEG, and an animated one is sent as
  its first frame whatever its size, which the line says (`the first frame of an image`). The line
  says when an image was
  scaled, from what to what (`[an image scaled from 6.8 MB PNG to 1.4 MB JPEG, 2000×1400, is
  attached; use its file <path>]`), so the agent knows it does not see the full resolution. The image is kept as a message's picture is: a file in the agent's folder of images in
  the data folder (`images/<agent>/`, which `<path>` names and the agent reads again; gone with the agent's session as the pictures of its
  messages are), and its name in `pictures` of the call's `agent.tool_served` (`events.md`); never
  base64 in the store or in an event (what the agent's own provider reports of the call, which
  holds the bytes, is stripped of them before it becomes an event). The call's card in the window
  shows it. **An image is not scanned**: masking reads text, and it cannot read a picture, so a
  secret a screenshot shows reaches the agent as it is. A provider that cannot take an image in a
  tool result (OpenCode) gets the line. `fs_read` of an image file and `web` `read` of an image
  page give their image the same way, with the same limits (`tools.md`, "Files", "Images"). A call the user allowed later (`tools.md`, "The gate")
  is answered by a message: its image goes with it, as the pictures of any message of the agent.
  A **sound** and a **resource** have no place in a result: each is left out with one line saying
  what it was and how big.
- **Every call is recorded** as an `agent.tool_served` event of the agent (the action and its
  arguments in the arguments, cut and masked as all are), and a connection that starts, stops,
  fails or is cut off says so in `connection.changed` and `connection.cut_off`, and one whose
  version alone moved in `connection.version_moved` (`events.md`).

Calls to one connection run one at a time, in order: a browser or a desktop has one state. A call
has 120 seconds, then it is cancelled and answers `the call failed: …`. The server starts at the
first call, stays while a session of any project runs and for ten minutes after, and its whole
process group is stopped then, with the daemon, and when the connection is turned off. **A
browser stops when unused** (#1765): each browser of Playwright MCP's (each `session`, a server
of its own, below) is stopped, its server with it, once it has had no call for its idle time,
whatever other agents do: `idle_minutes` of the declaration, 1 to 120, ten when it is not set,
changed without a restart of the browser that runs (it is not what trust is given to). A
browser shown on screen is not stopped while it is shown: its time counts from when it is
hidden. Its card folds away as its browser ends, and the next call starts it again on its
profile, which keeps its sign-ins, its answer ending with `Flottille: the browser was stopped
after <n> minutes with no call; it started again on its profile, which keeps its sign-ins`.
agent-browser's browser (#1865) stops the same way, each Chrome on its own time: the server's own
and each `--session` an agent opened count from the last call that used them, with the same idle
time, unless the browser is shown. The daemon closes one past its time through the server that
runs (`agent_browser_close`, with that session for one of its own, a command that starts no
Chrome), its card folds away, and the next call to it starts it again on its profile and says so
in the same sentence. Its server stops once none of the Chromes it used is left and its idle time
has passed since its last call; one stopped for anything else (a review, an edit) leaves the
browser running, which the next server finds (below). A server with no browser keeps the rule
above. **A
session's browser tabs close with it** (#1846). Each tab records the agents that acted in it, and
when unsure it records more of them, never fewer: too many only delay a close, too few would close
a tab another agent or the user still uses. An agent acted in each tab opened while its action
ran (by the action, a popup it caused, or the user or the browser meanwhile: the daemon cannot
tell them apart) and in the tab its action went to, the one current before it (agents of
Playwright MCP navigate the current tab, so a tab another agent opened becomes theirs too). An
action on the tabs themselves (a new one, a switch, a close, their list: `browser_tabs`,
agent-browser's `tab_*`) goes to no tab that was there: what it opens is its own, and a tab the
browser falls back to once it closes the agent's is not the agent's. Under the action's turn
the daemon reads which tabs are open before it, and which one is current, and again in the look
after it. A tab no agent acted in (the user's, in a shown browser, or one the browser opened
alone between actions) is no one's, as is a popup that opens after the action's look, until an
agent acts in it. A look that fails after an action, while the browser runs, keeps what the
agent acted in all the same: the tab current before it, and the tabs the next look there finds
opened since the action (when what was open before it is not known, only tabs that have an owner
already). A tab that was there with no owner never takes a first owner so, and the agents waiting
so for a browser that ended own nothing of the next. Playwright MCP's tabs are told apart by the daemon's marks on its page objects
(below, "A card per tab"), which a browser started anew gives again from 1, so the tabs of one
that ended are forgotten. agent-browser's by its own ids, read with the daemon's own
`agent_browser_tab_list` in the session of agent-browser's the action went to (its server's, or
one an agent opened with `session`, another Chrome), and only while that session's Chrome runs:
each tab's CDP target id when the answer gives them, else its `t<N>` id (agent-browser 0.27.1 and
later, never given again by one Chrome), from the structured answer or its lines; the tabs of a
Chrome seen ended (by the window's watch, or before an action) are forgotten, the next one giving
its ids again, and a version whose tabs have no id, named by their place alone, has its tabs
owned by no one. A session whose socket does not accept at once (its daemon busy) is neither one
that ended nor one that runs (#2606): it is looked at again, a fifth of a second at most. Still not
told before an action, the tabs known are kept and the daemon goes first to the agent's own tab, or
to a new one when it has none or that one is gone, then reads the tabs: that starts no Chrome the
action would not, and the action is neither refused for it nor made in another's tab. Not told
after an action, it is a look that failed (above). Not told as an agent ends, its tabs are closed
once the socket answers, ten seconds later at most; past that they stay, which the daemon's log
says. Playwright MCP's browser whose processes cannot be read keeps its tabs' agents too. A browser started again on its page (a switch between shown and headless, by the
user or an agent, or a login, which may reopen at another address) gives each tab it reopens the
agents of every tab it had; agent-browser's sessions of their own, which such a switch does not
restart, keep theirs. When an agent ends or fails (`agent.ended`, `agent.failed`, each of a tree
that stops, deepest first), it leaves each tab it acted in, in every browser of every connection,
and a tab whose last agent it was is closed, by the daemon's own call under the browser's turn,
after the call that runs (one whose agent ended as it ran records its tabs, then closes them):
`browser_run_code_unsafe` closing the pages it marked for Playwright's, `agent_browser_tab_close`
with each id for agent-browser's, or agent-browser's command line (`tab close <id>`, with
`--session`) when its server stopped and its browser outlived it, only in a Chrome that still runs
(a command would start one that ended). The look after it takes them out of the card. A browser
left with no tab open stops at once, its server with it, rather than after its idle time. For
agent-browser's, a session whose every tab was closed so is closed whole: one of its own by
`agent_browser_close` with that session, the server's own with the server and the browser's
network, unless one of its sessions of their own may still run (whoever acted in it: an agent,
the user; any state but closed or gone; not one that same end closed whole), which shares both: then the server's own Chrome closes alone (`agent_browser_close`) and
the server stays. A tab no one owns
is never closed by an end: it is left to the rule above. **A session acts in its own tabs only**
(#1937): the browser stays one per connection, its profile and sign-ins shared, and its tabs are
mapped to sessions. An agent's action goes to the tab it last acted in (one it opened, or one of
its session it selected), while that tab is open; else to the current tab when it is the agent's
own; else to its own it opened last; else the daemon opens it a new tab first
(`browser_tabs` `new`, agent-browser's `tab_new`), which is its own: its first action opens one.
Going to its tab is the daemon's own call before the action (`browser_tabs` `select`, by the
tab's place among the marks read before it, or agent-browser's `tab_switch` with its id), so the
action never goes to the browser's current tab when that is another session's; one that cannot
be made fails the action, nothing done. Selecting or closing a tab (`browser_tabs` `select` or
`close`, by its `index` or the current one; agent-browser's `tab_switch` or `tab_close`, by its
id, its `t<N>` id or its place) is refused when the tab is another session's, naming it
(`refused: that tab is another session's, the session "<title>" (agent <id>)'s: act in your own
tabs only: your first browser action opens one`), or no session's (the user's, in a shown
browser, or one the browser opened alone), which is not driven. A tab of the session is one an
agent of its tree acted in: a child acting through its root's connection owns its tabs as above,
and may select its root's. Machines are one: an agent of another machine reaches a browser here
only as an agent of this machine (above), mapped the same way. The tools' guide says it in one
line ("Your own tabs only: your first action opens one, and another session's tabs are not yours
to select or close"). A close the server does not answer is
logged in the daemon's log and never holds nor fails the end. An agent of another machine reaches
a browser here only as an agent of this machine (a child or a session it launched here,
`docs/remote.md`), whose tabs close as it ends here, with its launcher's tree. A server that
fails to start answers `the call failed: the connection could not start: <what happened to it>`,
and is tried again at the next call, never in the background. What happened is how its process
ended (`the server exited with 2`, `the server was killed by signal 9`, `the server closed its
streams but is still running`, `it did not answer within 30 seconds`, or the program not found as
the system says it) and the last three lines of its error output, masked, each cut at 100
characters, the whole at 400.

**The server's `instructions`** (the text of its MCP `initialize` result, which many servers use to
say how to use them) are a third party's text like the actions' descriptions, and are kept with
them in the pin. They are **never put in the agent's context by default**: the agent reads them
through `help` with `for: "@instructions"`, framed as a third party's, cut at the same 4,000
characters. The judge does not see them.

**The daemon offers a server nothing but the tools.** It declares no client capability: a server
asking for sampling (a model call outside the gate), elicitation (a question that would wait for a
human) or roots is answered with an error. The server's prompts and resources are not used.

**No classification to do.** A call of a connection is **to judge**: a card in Ask, the judge in
Auto (which sees the call as any, with the action's pinned description in a block of its own,
escaped, as the agent's words are), passed in Full and recorded as allowed by Full mode. The user
may change one action, never more than that:

| Setting | The call is | Use |
|---|---|---|
| **judged** (the default) | to judge | everything the user did not look at |
| **passes** | harmless: passes in every mode | an action that only reads, as the user decided |
| **asked** | base: always a card in Ask and Auto, with a strong warning, never the judge's; Full passes it | an action the judge cannot read |

The server's own annotations (`readOnlyHint`…) are shown in the review and never used: they are
the server's claim about itself. What stays refused in every mode stays refused: an action that
is off, arguments that do not fit, a limit, a cut-off connection, a call of a replaced agent.

**Limits on arguments.** `only = { app = ["gedit", "Files"] }` says that an argument named `app`
may take those values and no other, wherever an action's pinned schema has an argument of that
name: another value, or none where the action takes one, is refused, naming the limit. It is the
one thing the gate can hold for a server it does not know. The review lists, for each limit, the
actions it covers and those it does not, so that a gap is seen before it is used.

**Pinning.** Third-party text put in the agent's context is how a tool is poisoned, and a server
that changes after the user trusted it is a rug pull. So the user's trust is in **what they
read**:

- **Added = accepted** (decision 16). When a connection is added, or its declaration edited, and
  it is on, the daemon starts the server, lists what it announces and **pins it at once with every
  action judged**: Flottille records the server's announced name and version (MCP `serverInfo`),
  its `instructions` and, for each action, its name, description, argument schema and annotations,
  and the agents have the tool right away. It is the user's Accept, by the same code (a review,
  then an accept with nothing said: one pin writer, not two), and the gate is unchanged: judged
  means the judge in Auto, a card in Ask, and passes in Full. The review stays in the row's menu
  to read the instructions, turn actions off, and set them **passes** or **asked**; the toast
  after Save says that the tool is given and offers it. **A connection added while the extension
  or the connection was off is pinned the same way when it is turned on**, by the extension's
  switch or the connection's own (the toast of the switch says which tools were given). So is one
  that needed a sign-in: its first review failed, and it is pinned once the sign-in ends. The
  connection waits **awaiting review**, its tool given to no agent, only where the daemon could
  not pin it: its server does not start (`failing` says why), it is signed out, it was cut off
  (an edit does not accept what a cut-off asked the user to read), or it has a pin and its server
  now announces more than another version (below); the user's Accept is then the pin, as it was.
- **At every start of the server**, and whenever it says its tools changed
  (`notifications/tools/list_changed`), the daemon lists them again and compares with the pin.
  **A new version that changes nothing agents read passes on its own** (decision 16): when the
  server's `serverInfo` differs in `version` alone and the instructions and every action (name,
  description, schema, annotations) are the same, the pin moves to the new version, the settings
  stay, the connection is not cut off and an inbox line says it (`connection.version_moved`:
  `almanac 1.0.0 → 1.1.0, nothing changed in what it gives agents`). The comparison is exactly the
  pin's, strict: anything else that differs, a doubt, is a change. An adapter applies at every
  version of its server (a Playwright release keeps it), so a move keeps its locks and refusals.
  **Any other change cuts the connection off**: another server name, other instructions (given,
  removed or changed), an action added, removed or changed
  in its description, schema or annotations. An action name that is not made of letters, digits,
  `_`, `-` and `.` (48 at most) is never offered and is said in the review.
- **Cut off**, the tool leaves the lists of every session, as a tool that could only
  refuse is not listed (`tools.md`, "When the tools change", with the `tools` delivery: `- conn_almanac:
  gone`); a call already running ends as it began; the server is stopped once it is done; an
  **inbox item** says that the user is needed, naming what changed.
- **The review** is a **diff** in the window, between the pin and what the server announces now:
  the version, the instructions (the old text and the new, line by line), each action added
  (whole), removed, or changed (the old text and the new, line by
  line), the unchanged ones folded away. Texts are shown as plain text, never as Markdown. The user
  accepts, or leaves the connection off. **Accepting keeps the settings of the actions that did
  not change and puts every new or changed one to judged** (turned on, as the user has just read
  it): the review proposes exactly that, so a client that answers it back changes nothing. The
  review of a connection that nothing cut off shows no change, its actions folded away, and is the
  place to set them.
- **A declaration the user edits** (the command, its arguments, the URL, the variables, the limits,
  whether an adapter's browser is shown) is a different server as far as trust goes: what it announces is
  pinned again at once, as when it was added, against the last pin: the settings of the actions
  that did not change are kept.
  **But never a change nobody read**: a connection that has a pin is pinned at once only if what
  the server announces differs from the pin by its version alone (or not at all). A server that
  changed its instructions or an action since the user read them, and has not restarted since
  (so nothing cut the connection off yet), would otherwise have that text pinned unread by an
  edit that has nothing to do with it; the connection then waits for its review, with the diff,
  and the toast says a review is needed. Its sentence, its switch and its excepted projects are
  no new server.

The pin and what the user decided in a review (which actions are on, which pass or are always
asked) are kept, once per connection, together in the extension's own space of the store
(`ext_connections_…`), and not
in the file: an edit by hand could not mark a new action as passing without anyone having read it.

**Turned off.** The extension's or the connection's own switch: the tool leaves the
agents' lists at once ("Activation"), no call reaches the server, and it is stopped once its running
call ends. A call that was running when it was turned off answers `the call failed: the connection
was turned off while it ran; it may have been performed`.

**In the window.** **Connections** is a row of Settings' Features (decision 23), its tag `2 on`
(the connections ready) or `Off`. Its page follows rule 14: the switch **Use connections**, its
sentence ("Your MCP servers, each given to every agent as one tool. Their calls go through the
judge like any other.") and its usage line ("Add a server once; every session of every project
gets it. A change in what it gives agents stops it until you review it."), shown while it is off. On, under
them, **Servers** (a count, **New server**) in the list pattern (rule 7 of `reference/gpui.md`):
one row per connection, its plug, its name, the version accepted as a tag, one line of its state
(`On · 12 actions`, `Waiting for its first review`, `Waiting for a review of your edit`,
`Stopped: new version, review it`, `Signed out: sign in again`, `Failing: …`, `Off`) and a "⋯"
menu (Edit, Review, Turn off or Turn on, **Sign in** for a URL, Remove…, which asks in a
confirmation). One that all machines declare and this machine does not has no Remove…, and says
`From all machines` under its row (`docs/remote.md`, "Settings for all machines"). A click on a row
edits it. **Sign in** asks `connection.login` and opens the address
it answers with the system's default handler; meanwhile the row says `Signing in: finish it in
your browser`, and a toast says how it ended (`Signed in to notes`, or why not), as it says a
connection signed out or whose tokens were not saved.
Adding or editing one is a form dialog: its name (not editable once made), what it is for, how it
is reached (radios: a program, its command one line split as a task's, shell syntax refused under
it; or a URL), its variables (a program's), each a name and a vault entry picked among those
every project sees and no other use is bound to, or its **Secrets of its requests** (a URL's), one
line each: where it goes (a header, a query parameter, a cookie or basic authentication), its name
(not for basic), its prefix (a header's, as `Bearer `, kept as typed) and its vault entry (the name
and the prefix fold away under a place that does not take them, and are emptied), the old
header lines among them as header lines with no prefix; a save sends `headers` (the lines with no
prefix, as they always were) and `secrets` (the others, in the form's order), so that one that
changes nothing leaves the declaration and its digest as they were, and its limits (an argument and its values,
separated by commas). The projects a connection excepts are not in the form yet: the command line
sets them. **Review** opens the diff in a wide dialog (640 px, `Modal::wide`), its server and its
version (`almanac 1.0.0 → 2.0.0`), a search field and filter chips under the title, a bar and the
count of each setting above its buttons, so that a server with dozens of actions is read without
scrolling a page of cards (#850). The actions are **triaged by setting**: one compact row each
(a checkbox, its name, the first line of what it does, and one pill, a compact select of `Off`,
`Allowed`, `Judged` and `Asked`, each with its sentence), in groups `Asked`, `Allowed`, `Off` and
`Judged`, each folding, a group drawn only while it holds a row; a row set to another setting
folds away in its group and unfolds in the new one. A row unfolds on a click into the whole
description and arguments as plain lines (`−` the old one, `+` the new one), the server's hints
(shown, never used) and the four choices, each with its sentence (`passes` is the word of the
daemon, never shown). Everything is `Judged` until the user picks another, and a changed action
too. The search filters by name and description; the chips filter by setting and, in a re-review,
by `New`, `Changed` or `Removed`, each counting what it would show. Ticking rows unfolds a bar
(`2 selected`, `Off`, `Allowed`, `Judged`, `Asked`, `Clear`); the pill of a ticked row sets every
ticked row. The server's instructions are one row, folded to their first line (`Changed` and a
count of lines in a re-review), unfolding into their lines. A re-review starts with **What
changed** (the new, changed and removed actions, with their tags), then one dashed line, `31
unchanged` and what they are set to (`3 allowed · 1 asked · 1 off · 26 judged`), which unfolds the
same groups, and unfolds by itself while a search or a chip finds one of them. The limits and what
they cover, the names never offered, come last. Each variable and limit control has its label.
**Accept** pins what was read with those settings. Nothing of it is per project. **Save**, on a
server that is on, gets it pinned at once ("Pinning"): the daemon's answer says whether this write
gave the tool (`given`), and the toast then says `Server almanac is given to agents`, `Every
action is judged.`, with a **Review** button that opens the review. One that is not given says why
under its title: its server did not start (`failing`), or it announces a change nobody read (a
**Review** button); a server added while Connections is off says it is given when it is turned
on. The form's button reads `Adding…` or `Saving…` while the daemon lists the server's tools (30
seconds at most) and cannot be pressed again. Turning Connections on, or a server on, gives what
waited, and its toast says so (`Server almanac is given to agents`, or the number and the names).
A call held for
the user is a card as any, titled `Call write on the connection almanac`, its line the
connection, the action and its arguments. **An agent's request to write a connection** is a held
request, where held requests appear, as a card of its own (#854): the same fields as **New
server**, filled with what it would write and read-only, an edit's changed fields with their old
value struck above the new one, a `set` its settings, **Where its secrets go**: one line per vault
entry the declaration names, with the entry's host (its `url`, or "no address") and where it goes
(the connection's host, or the program's environment), in the warning colour and tagged when they
differ, under a warning (an entry that names no address is said as such, `bound to no address`, and
tagged `No address`, not as another host), and **Accept**, **Edit** and **Refuse** (a quiet button that answers at
once, as the rail's Deny: it writes nothing, so nothing is confirmed). **Edit** opens the server's
form over the page the user is on (the session: it is not left) with the agent's values, the secrets of its requests among them, and says it answers the
request `#N`: its Save writes the user's values and answers the request, its Cancel leaves it
waiting (`connection.add`/`.edit` with `request`), which it decides under the file's lock before it
writes: a request accepted meanwhile is refused to the Save, and only one of them writes. That Save
is held to Accept's rules for secrets, on what it writes and under the file's lock: it waits, as
Accept does, while a vault entry the connection names is not made yet, and a secret line new to the
connection goes only to its entry's own host (the user's own form, answering no request, binds
freely). A request whose declaration changed since it was asked says so, and Accept is not
offered; an entry that is not right yet is no such change: its line and its **Share** or **Bind**
unfold under **Where its secrets go**, and fold away once the user mended it. When Accept answers that the request names a vault entry that is not made yet, the dialog
shows a **New entry…** button per missing entry beside that answer (only that one: no other
failure offers them, and they fold away with their block when it goes): it opens the vault's own entry
dialog on the entry's name and, as its address, the host the request sends it to, the secret left
for the user to type there (the request's dialog never holds it); it opens over the request's
dialog, which stays under it: Escape or Cancel returns to it, and once the entry is saved it
reads the request again, and Accept goes through once the entry exists. **Accepting a request whose write needs a review leads into that review** (#1031). The edit is
pinned only once read, so an accepted `add` or `edit` whose server now announces an action nobody
read (a new one, or one that changed) is written and then waits **awaiting review**. The daemon's
answer to the Accept says so (`approval.approve` waits for a connection's write, as the user's own
Save does, and answers `connection: {name, state, review}`), and the window opens the review of the
connection at once, over the page the user is on (the page of Connections, where the review is; the
kit's modal host will open it in place). The toast of the Accept says how the write ended (`The server almanac was saved`, or `was not written` with why), and the review opens only when the write succeeded. **Accept** in the review gives the agent its actions.
Closing it leaves the connection awaiting review, and a toast says so with **Review**. **A
connection awaiting review is something that waits for the user**: the inbox lists it
(`connection.awaiting_review`, as a connection cut off is), and the session of the agent whose
request led to it shows a card, "<connection> waits for your review of its new actions", with
**Review** (it unfolds when the connection starts to wait and folds away once it is reviewed,
removed or turned off). **The agent is told what is happening**: the delivery that answers its
request says it was accepted and that the connection waits for the user's review of the actions it
names, and a second delivery says whether the user reviewed it (its actions are given) or left it
off; it is never told to send the user looking for a menu. **A request on a connection awaiting
review is not refused for that**: it is held like any other, and its card says first that the
connection waits for its review, with **Review** beside it; a `set` is written to what the user
read, so its Accept waits for that review (`approval.approve` answers why, the request still
pending) and goes through once it is done; on a connection off, disabled, cut off or signed out, which
has no review to wait for, it goes through as before. A second accepted edit while one waits
replaces the first card and delivery of that agent: one card, one delivery.
Everything animates as the rest of
the window does: the servers fold away and unfold with the switch, a row unfolds when it arrives and folds away
when it leaves, a field that a radio or a switch needs unfolds under it, the dialogs rise and
fade, the review crossfades from its skeleton; in it, the server, the adapter's sentence, the bar,
the search and the chips come one after the other, a row that changes setting folds away in its
group and unfolds in the other, a group that empties folds away, the bar of the ticked rows, the
rows, the instructions and the `unchanged` line unfold, and what is off fades.

**What it does not protect.** The server has the user's rights, and what an agent reads from one
connection may go to another place ("Open questions", 3). Flottille sees the name, the
action and the arguments of a call, never what the server then does with the machine, and it does
not read the arguments for paths or addresses. A server that is wrong, compromised or just
powerful can act as the user, and no mode changes that; this is Full mode's limit
(`design.md` §7.1), and the reason the user installs only what they would run as a CLI.

**Signing in with OAuth** (#674). A URL connection whose server answers `401` until it is given
an access token (Atlassian's Rovo is one) signs in once in the user's browser, as the MCP
specification's authorization says (`reference/mcp-authorization.md`, revision 2026-07-28, what
is followed and what is left out): `flottille connection login <name>`, or the connection's
**Sign in** in the window (#672), which opens the sign-in address only when it is `https://`,
or `http://` on this machine, and says why in a toast otherwise. The daemon reads the server's challenge, its protected resource
metadata (RFC 9728) and its authorization server's metadata (RFC 8414, OpenID Connect discovery);
it uses the `client_id` the user declared, else Flottille's own client metadata document (an
`https://` address that serves as its client id, when the authorization server takes them: nothing
is registered), else registers itself (RFC 7591) when the authorization server lets it; the authorization code comes with PKCE `S256`, `state` and the `resource`
(RFC 8707) to a one-shot loopback redirect on `127.0.0.1` and a port the system picks, which waits
five minutes; a redirect with another `state` is refused and its code never exchanged. The
browser is opened by the client the user asked from, with the system's default handler.

- **The tokens are a vault entry bound to the connection** (`vault.md`, "Bound to its uses"),
  `<name>.oauth`: never in a file nor the store, never shown, each of them masked from the
  moment it is received. The server is reached with `Authorization: Bearer` on every request.
- **Refreshed before they expire**: an access token that expires within a minute is refreshed as
  the server starts, and a running server whose token comes within that minute is started again,
  with the refreshed one, before the next call.
- **A refused refresh signs the connection out**: its tokens are removed, its tool leaves every
  session as a cut-off's does (with the `tools` delivery), it is **signed out** in
  `connection.list`, and an inbox item asks the user to sign in again
  (`connection.signed_out`). Signing in gives the tool back as the user accepted it: the pin is
  the server's, not the sign-in's, and no review is asked.
- Not signed in, the server's `401` makes a review or a call fail saying to sign in.
  `client_id` is not part of what trust is given to: changing it asks for no review.

**Shared with another machine** (#833, `docs/remote.md`, "Connections"). An `https://` connection
goes to another machine of the user's, a runner, with **Share with…** in its row's menu (or
`flottille connection share <name> --machine <m>`): its declaration, and the vault entries it names
when the user turns on **Share its vault entries too** in the dialog, which lists the runners
online. A command, an `http://` URL and an `https://` URL of this machine are this machine's own and
are not offered (`refused` by the daemon). The tokens of a sign-in never go: each machine signs in
for itself. The toast of a share offers **Sign in on <machine>**, and so does the row's menu while
the window runs; it signs in the copy there, its redirect carried back through a tunnel, and a
line under the row says the copy's state (`On server: not signed in yet`, `signing in, finish it in
your browser`, `signed in`): it unfolds when the connection is shared, and its words fade from one
state to the next. The dialog rises and fades as every dialog does.

**As built (#560, the daemon).** The frame gained `Scope::Global` (no switch nor setting of a
project: a project's `[extensions.connections]` is refused), `declared` (the extension's own
list of tables, `[[connections.server]]`, checked by it, written through the frame's `rewrite`),
`dynamic` (tools named at run time, given to every agent of a project but those an extension
launched, gated, performed and described to the judge by the extension), and `needs_you` (its
events the inbox lists, kind `connections`). The pin and the settings are in
`ext_connections_connections`. A `help` action of a server's is not offered, as `help` is
Flottille's. The server's environment is a run's (forge tokens emptied, no `XDG_RUNTIME_DIR`, no session bus
and no runtime folder: `docs/vault.md`, "The runtime folder"),
its folder `$XDG_STATE_HOME/flottille/connections/<name>`. A URL is reached with no proxy,
whatever the daemon's environment says. Accepting stops the server the review started, and no
server of the connection starts until the pin is written: a change it announces before the accept
is compared with the pin at its next start. A review of an accepted connection whose server is not
what was accepted does not keep it running: a call compares the server it starts, never one
already running. Its tools are listed one listing at a time (notices that come during one make one
more, and a server that starts begins afresh, whatever the stopped one left), within the start's 30 seconds,
100 pages and 1,000 tools: past them it is cut off, saying why. Every vault secret a connection
reads is masked from then on, even when the keyring was locked at the daemon's start, in the
instructions and the texts of the actions it announces too (a server may echo what it was started
with): they are masked before they are pinned, stored or shown. A server's
own words in a failure (an error result, a JSON-RPC error, its first error line) are framed as a
result is, and a cut-off says its name and version masked and cut at 100 characters. So is why it
failed to start (how it ended and the last lines of its error output, or the error), in `failing`,
`connection.changed` and the review's error, and why its tools could not be listed, in the daemon's log: masked first, then cut,
so that no secret is cut in two.

**As built (#851).** One function, `pin_at_once`, runs `connection.review` and then
`connection.accept {name}` for a connection that is on, enabled, awaiting review and neither cut
off nor signed out, and says whether it pinned. It is called by `connection.add` and
`connection.edit` (which answer once it is done, with `given`: the server is listed within the
review's 30 seconds, and one that fails leaves the connection awaiting review with `failing`), by
`extension.set` when Connections is turned on (every declared connection, at the same time, the
names given in the answer's `given`), by `connection.edit {enabled: true}`, and by the end of a
sign-in (`connection.signed_in`). Its accept refuses what nobody read: where it writes the pin,
under the connection's turn, it compares the listing it pins with the pin that is there, and with
a pin a difference other than the version stops it, the connection waiting for its review. The
comparison is on the very listing written, so that a review that comes in between cannot slip
another one past it. A version-only change is found where a server starts for a call (a server already
running is never compared, as before) and moves the pin there, under the connection's
one-call-at-a-time turn, so that no accept writes a pin at the same time; the event and the
`connection.changed` come only if the pin was written. An accept with no review due sets the
settings alone, under that same turn and from the pin as it is then: a pin moved a moment before
is never written back. A review the user asks for is not a start of that kind: a review that
finds a new version shows it in the diff, and Accept pins it.

**Adapters** (#852). Every connection stays generic, but Flottille knows some servers and adds
what is specific to them. An **adapter** is a small piece of Flottille's code for one server,
recognised by what the server says of itself at `initialize` (its `serverInfo` name, e.g.
`Playwright`, **at any version**), **never by the command line**. Any other server is the generic
connection. A server an adapter knows is **never a generic connection** (#1764): the user installs
the version of their choice, and a generic connection would offer what the adapter locks (a script
run in the server, the browser's cookies and storage) and drop its login and its confinement. So
the adapter applies at every version: its locks hold by what an action is, an action it does not
know waits for the user, and what it relies on is checked as the server and its browser start,
not assumed from the version (Playwright MCP, below). A version newer than the newest Flottille
was tested on is a line of the review, not a refusal. There are two adapters, Playwright MCP's and
agent-browser's (below), the user choosing per connection. What an adapter may do, and nothing
else:

1. **default settings** of the server's actions at the first pin, which the user may change, and
   actions it keeps **off while it applies**, which no setting turns on (`connection.accept`
   refuses one, saying why);
2. **actions of Flottille's own** added to the connection's tool, served by Flottille, named
   first in its pinned description and in `help`, described by `help` like the server's (not as a
   third party's text), and judged as any action is (the user sets no setting on them, but on
   `responses`, below, off until they turn it on); a server's action of the same name is not
   offered;
3. **options of the server's start**: a trusted file Flottille writes in the connection's folder,
   passed with the server's own flag. The adapter is known once the server said what it is, so
   the start takes the adapter of the pin, and a server that turns out to be another (its first
   review, a version that moved) is started once more with its own options.

A line of Flottille's own (not the server's) is added to what `help` with `for: "@instructions"`
gives. The review (`connection.review`, its `adapter`) says that the adapter applies, what it
changed, what Accept would pin, and, for each action it keeps off, why (`locked`); the window
shows that sentence under the server's version, above the bar of what is left to the judge, so
that the user reads why `login` would be refused (a proxy in the connection's `env`, an entry on
plain `http`) before Accept, and what the adapter changed unfolds under it. A kept-off action has its pill disabled (`Off`), no box to tick it with, so that the
bar never sets it, and the line saying why in its unfolded row instead of the four choices. The
user can still change every other setting.

**Playwright MCP** is one agent's browser (#1718), one of the two adapters, for `@playwright/mcp`
**0.0.86** at the newest, which says it is `Playwright` at the version of the playwright-core it
carries (`1.66.0-alpha-2026-11-18`). The adapter applies at every version, since a version may
move its tools, the folder its socket is bound in or how it writes its snapshots, each of which is
checked rather than trusted:

- an action is locked by what it is, at any version (below), and one it does not know comes in
  off: a version that adds one is cut off until the user reviewed it, and the review says
  `Flottille's adapter does not know <action>`. A known action whose schema takes new arguments
  is off the same way until the user turns it on (the review names them), and an argument shaped
  like a file's path or a script (`filename`, `path`, `function`, `code`, `expression`, `script`,
  or a name ending so, in any case) is refused on every action;
- the options Flottille starts it with (`--config`, `--user-data-dir`, `--output-dir`,
  `--no-webmcp`, `--headless`): a Playwright server that refuses one (`unknown option`) does not
  start (another server's refusal keeps its own words);
- as its server starts, before the first call of the agent's, or a login, reaches the page:
  Flottille takes a screenshot of its own (`browser_take_screenshot`, which launches the browser
  and writes a file) and checks that the file is in the output folder it gave the server
  (`--output-dir`), that no process of the server's (Chrome among them) holds a Unix socket bound
  outside the connection's vault and display folders (read from the processes' own descriptors and
  `/proc/net/unix`; an abstract socket is in no folder), and that the browser's socket is under the
  runtime folder Flottille gave it (`$XDG_RUNTIME_DIR/playwright`). The sockets are checked again
  after each of the agent's actions, and so is the snapshot: none of that action left in the
  output folder unread (its answer linked it as Flottille reads it, below).

A version that fails one is stopped, no call of the agent's reaching its page and no secret typed,
and does not start again until another version answers, the user accepts a review or turns the
connection off and on: kept in the store, so a daemon started again never runs it. The review, the
connection's list and the agent's call say what changed, the version, the one Flottille was tested
on, and that an issue should be filed. Each bump of the tested version is a
pull request that checks those three again. Unlike agent-browser (below), whose Chrome listens on
two TCP ports no token guards (its DevTools and its stream), which only a network namespace of its
own (passt's `pasta`) keeps from the runs, and which breaks the `*.localhost` names of the user's
own servers, Playwright runs Chrome on `--remote-debugging-pipe`: **no TCP port at all**, so the
browser runs on the user's own network, with no namespace and nothing to install but Node.js and
the browser itself.

- **The user installs it, Flottille does not.** The connection's command runs `playwright-mcp` by
  its name (or the path the daemon's `PATH` finds), or `@playwright/mcp[@<version>]` through
  `npx`, `bunx`, `pnpm` or `yarn` (`dlx`/`exec`, no option but `-y`): never through another
  program (`env`, a shell, `node -e`…), which could set the environment after Flottille did, and
  never another package of that name. Node.js, the package and the browser are the user's:
  Playwright MCP drives the Google Chrome installed (`/opt/google/chrome`) by default, else the
  command adds `--browser chromium` after `npx playwright install chromium` (measured: without
  either it fails at its first call, saying which), or `--executable-path <path>` for the
  Chromium the system installed (#1763, below). A command whose program is not found says what
  to install (`npm install --global @playwright/mcp`: Flottille never forces a version), and
  Playwright says itself when its browser or a system library is missing. Flottille bundles
  nothing of it.
- **Its options are Flottille's, and a short list of the user's.** Flottille adds `--config` (a
  file it writes in the vault folder: Chrome's arguments, the shown window's class and a 32 MiB
  disk cache, which no option carries), `--user-data-dir` (the profile, in the folder of the
  connection's browser, `browsers.rs`, which no other command reaches), `--output-dir` (the
  vault folder's `output/`), `--no-webmcp` (a page would otherwise add tools of its choosing to the
  connection) and `--headless` unless shown. The configuration says `headless` too, either way:
  left unsaid, Playwright MCP runs headless on Linux wherever no `DISPLAY` is set, a Wayland
  session's included (#1798); a shown Chrome also gets `--ozone-platform-hint=auto`, so it draws
  on the session's own display server. The card says `shown` only once Chrome runs with no
  `--headless` (nor `--ozone-platform=headless`) on its command line; Show that started one
  headless anyway says why. The command may give the program only `--browser`
  (a Chromium: `chromium`, `chrome…`, `msedge…`), `--device`, `--mobile`, `--viewport-size`,
  `--user-agent`, `--timeout-action`, `--timeout-navigation`, `--timeout-settle`,
  `--console-level`, `--test-id-attribute`, `--snapshot-mode`, `--codegen`,
  `--block-service-workers`, `--allowed-origins`, `--blocked-origins`, `--redact-url-params`,
  `--sandbox` and `--no-sandbox`: any other is refused, by its name alone, before anything runs
  (a list of the dangerous ones, `--cdp-endpoint`, `--endpoint`, `--extension`, `--init-script`,
  `--init-page`, `--port`, `--host`, `--proxy-server`, `--secrets`, `--storage-state`,
  `--shared-browser-context`, `--caps`, `--isolated`, `--config`…, would never be whole).
- **The system's own Chromium (#1763).** The command may give `--executable-path <path>` only
  for a browser the system installed: an absolute path under `/usr/bin`, `/usr/lib`, `/usr/lib64`
  or `/opt`, named as a Chromium (`chromium`, `chromium-browser`, `google-chrome…`, `chrome`,
  `msedge…`, `brave…`), resolved one part at a time as the kernel does, each folder, link and
  file met (those of every link's target included) owned by root and written by no one else, the
  file a regular executable the user cannot write (`system_browser.rs`). Anything else is refused before anything runs, saying why
  but not the path: the program named runs as the browser, with its profile and the passwords a
  login fills. The check runs where the connection's server runs, as every check of its command.
  The browser is confined as any (Landlock grants every path but the runtime folders and the
  profiles, the namespace empties those: `/usr/lib/chromium` is read and run as `/opt` is). A
  snap's Chromium (`/snap/…`) is refused, saying why: it does not start confined (Landlock's
  `no_new_privs` keeps `snap-confine` from its privileges); a plain package does. The variables a
  distribution's wrapper reads (`CHROMIUM_FLAGS`, `CHROMIUM_USER_FLAGS`, `CHROME_WRAPPER`, which
  add `--load-extension` or `--remote-debugging-port`, or run another program) are refused in the
  connection's `env` and dropped from the daemon's, as Playwright's are. Playwright is built for one Chromium version: as its server
  starts, the browser says its version (`--version`, run confined) and the user's playwright-core
  says the one it is built for (its `browsers.json`, beside the server's `@playwright/mcp`); more
  than two major versions apart, the connection's row in the window and `flottille doctor` say it
  may misbehave, naming both. It is not refused. So is the connection's `env` setting any of Playwright's variables
  (`PLAYWRIGHT_MCP_…`, one per option, `PWTEST_…`) or a folder of the browser's (below); those of
  the daemon's own environment are dropped from the server's.
- **Its one way in is a Unix socket, out of every run's reach.** Playwright binds the browser to a
  socket that drives it with no gate (another process measured it: the pages, the `HttpOnly`
  cookies) under `$XDG_RUNTIME_DIR/playwright/browser/`, else under `$TMPDIR/pw-<hash>/`: both
  variables name folders of the connection's, 0700, the vault folder's `run/` and `tmp/` (a shown
  browser's runtime folder is its display folder, which holds the Wayland socket alone, below), so
  no run reaches it. Chrome's own files outside the profile go there too (`XDG_CONFIG_HOME`,
  `XDG_CACHE_HOME`, `XDG_DATA_HOME`, its singleton socket under `TMPDIR`), and
  `CHROME_CONFIG_HOME` and `BREAKPAD_DUMP_LOCATION` are removed; `PLAYWRIGHT_BROWSERS_PATH` is set
  to where Playwright would have found the browsers the user installed (the daemon's own, else
  `ms-playwright` in its cache folder). The connection's `env` sets none of these, nor `HOME`.
  The profile is one per connection: Playwright refuses a second server on a profile in use, and
  several browsers are several connections, each with its card.
- **A page's API answers, without their secrets** (#1911). Both adapters add `responses`,
  Flottille's own read of the page's network, **off by default**: the user turns it on per
  connection, a switch in its review as a server's action is, and it is not listed until then.
  For each request the page made (the latest 20, `filter` keeping the URLs that hold a text), it
  gives the method, the URL, the status, the content type and the response's body when it is text
  (the bodies sharing the result's limit). **No header** of the request or the response, so no
  `Cookie`, `Set-Cookie` nor `Authorization`; **no request body** (a form's password); no body of
  a sign-in or token endpoint (a host's label or a path's segment, compared whole, that says
  `login`, `signin`, `signup`, `register`, `auth`, `oauth`, `token`, `refresh`, `session`,
  `password`, `verify`, `2fa`, `mfa`, `otp`, `callback`, `magic-link`, `me`, `whoami`, `userinfo`,
  `invite`, `reset`…, or that ends in `token`, `login`, `session`, `auth`, its extension left aside:
  `/users/sign_in.json`; `/api/authors` and `/tokenizer` are not). What it gives is masked: a query
  or fragment value whose name says a secret (a name holding `token`, `key`, `session`, `secret`,
  `pass`, `code`, `csrf`, `cookie`…, or that is `auth`, `sid`, `sig`, `otp`), every segment after
  one holding `invit`, `reset`, `verify`, `confirm`, `token`… (`/reset-password/<token>`,
  `/email/verify/<id>/<hash>`), the whole value of every JSON key that says one (`{"session":
  {"id": …}}`, `{"tokens": […]}`, `{"auth": {…}}`, a `csrf`), then the whole answer as every
  result is. The daemon reads it through the server's own `network_request(s)`, which stay locked, and
  only from a server whose **pinned schema** says it answers them apart: Playwright's
  `browser_network_request` must take `index` and a `part` with `response-headers` and
  `response-body` (a version that does not answers a request's whole detail, headers and request
  body among them), and the list's `static` (or an older `includeStatic`) is given as its schema
  names it; agent-browser's `agent_browser_network_request` must take `requestId`, which
  agent-browser serves only with `--tools core,network` (or `all`) on its command. Otherwise the
  switch is disabled in the review, `Off, not served: …` saying why, and Accept refuses it (so is
  an agent's `set`, from the pin or, before one, the review). A body that still reads as a
  request's detail (a section of headers, a `Cookie`, `Authorization`, `X-Api-Key` or
  `X-Auth-Token` line, a JSON with `headers`, `requestHeaders` or `responseHeaders`) is left out,
  saying so; a request whose index Playwright would not take is never asked for; a list in a form Flottille does not read says the requests could
  not be read, never that there are none. It runs as any action, in every mode, on the machine of
  the connection.
- **Refused before it is asked.** A `connections` write (`set`) that turns on an action an
  adapter keeps off is refused at once, with the reason, and never held for the user, who would
  accept what does nothing; the agent is pointed to `responses` for the network's. So is turning
  `responses` on for a connection never reviewed, whose server nothing says yet is a browser. An
  agent's `set` that turns `responses` on is held, as any, and it stays off until the user
  accepts.
- **The tools the agent sees** keep today's locks, by Playwright's names and by what a name
  says: `browser_evaluate` and `browser_run_code_unsafe` (a script in the page or in the server: masking replaces a secret's
  literal value alone, and its base64 came back, measured), `browser_network_requests` and
  `browser_network_request` (headers and bodies), `browser_drop` and
  `browser_pdf_save` (a file by its path, which reaches the profile), tracing, videos and
  recordings, and any action whose name, in lower case and without `_` nor `-` (so camelCase
  too), holds `cookie`, `storage`, `eval`, `runcode`, `script`, `javascript`, `exec`, `code`,
  `tracing`, `trace`, `video`, `record`, `network`, `header`, `route`, `cdp`, `devtools`, `pdf`,
  `upload`, `download`, `save`, `file`, `har`, `permission`, `extension` or `install` (a later
  version's `browser_run_code`, `browserEvaluate`, `browser_set_extra_http_headers`…) are **off
  and stay off**, never listed to the agent; the review says, for each, the word that locks it.
  The upload (`browser_file_upload`) is not locked by these words, nor its `paths` refused as an
  argument shaped like a path: it goes through the checks of its own (#1738, below). A `filename` of
  `browser_snapshot`, `browser_take_screenshot`, `browser_console_messages` or `browser_find` is
  refused (the answer comes back in the call's). A `url` of any action must be `http` or `https`
  with a host. An action it does not know (a later version's, or one of `--caps`, which the
  command cannot set) comes in off, the user's to turn on.
- **An upload goes through the daemon** (#1738). `browser_file_upload` sets the files of a file
  chooser the page opened; Playwright reads no file outside its output folder and its working
  folder, so the daemon resolves each path itself, on the machine the session runs on (from the
  agent's place when it is relative), with the checks Open makes on a shown document
  (`docs/tools.md`, "Showing a link"), a program refused rather than shown in its folder: the path
  given is no link, the real path is opened with no link anywhere on it
  (`RESOLVE_NO_SYMLINKS`: a folder that became a link since is refused) with `O_PATH`, so that a
  fifo or a device is told by its type and never opened to be read, and the file it finds is a
  regular file with no execute bit; it is then opened again to be read through that descriptor.
  One call sends 10 files at most, 20 MiB in all, checked before any is read. A file that fails
  is refused, saying why. Where
  the file is, whether it has another name (a hard link counts as outside the place: it may be any
  file the agent could link) and whether it holds a secret are read from the file opened and the
  bytes read, which are the bytes sent: the daemon writes a copy of them under the file's own name
  in a folder of the output folder (0700) and gives the server that copy; the answer says the path
  the agent gave, never the copy's. The copies stay while the browser is open, since Chrome reads a
  file only when the page sends it, maybe at a later action: they go when the agent closes the
  browser, when its server stops, and at the daemon's start. A file of the session's place in
  whose text the masking finds no secret is sent at once (asked when the user set the action to be
  asked). Any other, outside the place or holding what looks like a secret, is not refused: the
  call is held for the user like any call the gate holds (`docs/design.md` §7.2, a base call:
  never the judge's, passed in Full), the agent answered at once, and the request says which file,
  its size and the start of its content's SHA-256, the page's address (its card's) and why. The
  request also pins, as data and not as words, each file's whole SHA-256, size and real path, as
  the gate read them; so does a request made because the user set the action to be asked. The
  send compares the bytes it copies with that pin exactly (never through the masked words, which
  a `.env` of the agent's could make alike): another file, other bytes or another size is not
  sent, and the agent is told to call again. A call the gate let through at once is sent only if
  its bytes still would not ask. So a file swapped between the gate and the send, or after the
  user allowed it, is never sent in its place. Allowed, its answer is a delivery; denied, the agent is told. Without `paths` the chooser
  is cancelled. **The secret check is a heuristic on the text**: the masking's patterns and known
  values, on the bytes read as UTF-8; a secret in UTF-16, in a compressed or encoded file (a zip,
  a PDF's streams, an image) is not seen, and such a file of the place goes at once. **A file
  chooser left open** is Playwright's modal state, which refuses every other tool: when an
  agent's action meets it, the daemon cancels the chooser (`browser_file_upload` with no paths)
  and makes the action again, once. The tool's words say which files go at once and which ask. A
  connection pinned while the upload was locked keeps it off until the user turns it on in its
  review.
- **The snapshot after an action comes back in its answer.** Playwright 0.0.86 writes the page's
  snapshot after an action to a `.yml` of its output folder and only links it
  (`- [Snapshot](…/page-….yml)`), so the agent would have to ask again. Flottille reads that file
  by its name in the vault folder's `output/` (never through a link, 256 KiB at most), puts it in
  the answer as YAML, and removes it; a link to any other file of that folder (a screenshot's) is
  said without its path. The agent never sees a path of the folder.
- **`headed` is Flottille's own argument** of `browser_navigate`, which Playwright does not take:
  checked as a boolean and removed before the server's schema is checked and before the call is
  sent. `true` shows the browser, which restarts the server shown on the same profile (0.4 s,
  measured); any other action goes on in the mode that runs (below).
- **Show the browser: the agent chooses at each navigation.** A connection's server runs with the
  environment of a run, without the user's `XDG_RUNTIME_DIR` nor the display variables, so its
  browser is **headless by default**, always: no setting of the connection shows it (the key
  `headed` of an older `extensions.toml` is read and ignored). `browser_navigate` takes Flottille's
  `headed`: `false` or left out runs it headless, `true` shows it. The tool's words (`help`, the
  action's description, the line given with the server's instructions) say **when**: when the user
  must act in the page (sign in, a captcha) or see it; never to read a page. Shown, the server
  gets the session's display, **never the user's real `XDG_RUNTIME_DIR`** (it holds the session
  bus, hence the keyring, and the user's other sockets): the daemon makes a runtime folder of the
  connection's own, `$XDG_RUNTIME_DIR/flottille/display/browser-<connection>`, and
  `browser-<connection>-<session>` for another session (the prefix keeps it apart from a run's
  `run-<id>`, whatever the connection is named; 0700, removed when the
  server started with it stops), holding a hard link of the session's Wayland socket alone; the
  server's `XDG_RUNTIME_DIR` is that folder, with `WAYLAND_DISPLAY`; `DISPLAY` is given only when
  the session has no Wayland, and `DBUS_SESSION_BUS_ADDRESS` never, shown or not. That folder is
  the one part of the user's runtime folder Landlock leaves within the server's reach
  (`docs/vault.md`, "The runtime folder"). When it cannot be made the browser runs headless and the
  daemon says why, in the answer of the call that asked (`Flottille: the browser is not shown, it
  runs headless: …`) and in the connection's `headless`, never with the real folder. With X11 the
  browser can read the keys typed in other windows and type into them (a terminal's included), and
  on some Wayland compositors a client can capture the screen and the clipboard: the review says
  so.
- **The shown browser takes neither the focus nor the pointer, when the desktop is told not to
  give them.** Flottille never writes the user's desktop configuration. The configuration it
  writes gives the shown browser the launch argument `--class=flottille-browser` (its `WM_CLASS`
  class on X11, the `app_id` of its window on Wayland, read in Chromium's source; not run on a real
  compositor by the tests, which never open a window). No action of Playwright 0.0.86 exists only to
  raise the window; `browser_tabs` (`new`, `select`) may ask Chrome to activate it as a side effect,
  and stays, since an agent that works in several tabs needs it. The user's own rule matches the
  class `flottille-browser`:
  - Hyprland 0.55 and later (Lua): `hl.window_rule({ match = { class = "^flottille-browser$" },
    suppress_event = "activate activatefocus", no_initial_focus = true })`. Hyprland 0.53 and 0.54
    (hyprlang): `windowrule = match:class ^(flottille-browser)$, suppress_event activate
    activatefocus` and `windowrule = match:class ^(flottille-browser)$, no_initial_focus on`.
    Before 0.53: `windowrule = suppressevent activate activatefocus, class:^(flottille-browser)$`
    and `windowrule = noinitialfocus, class:^(flottille-browser)$`.
  - Sway: `no_focus [app_id="flottille-browser"]`.
  - X11, and the other desktops: the class `flottille-browser` is the `WM_CLASS` class, for the
    window manager's own rules.
  The window's switch *Show the browser* says it, in a sentence that names this section.
- **`login`** signs in with a vault entry bound to the connection, as before: only an entry of
  the calling agent's project (else no such entry), bound to this connection, with a URL that is
  a web address (`https`, or `http` on this machine), a username and a secret; the connection's
  `env` setting a proxy refuses it (the session and the password would go through it). **It signs
  in on the page the agent is on** (#2028): the agent goes to the application, follows it to the
  page that asks it to sign in (an identity provider's sign-on, often on another origin), and
  calls `login` there, at any moment it is asked again (a session that expired mid-task), with no
  other condition and no step before. The entry is the sign-on: its URL is the provider's, never
  the application's. A page of the origin of any of the entry's URLs is the entry's own, and
  nothing is typed into another. The page's address is read by the daemon's own
  `browser_run_code_unsafe` (`page.url()`, as JSON), never from an answer's text, which the page
  writes into (its title, its console, an address that holds `](`), before the agent's browser is
  stopped; a read that fails is said to the agent, never taken for no page. On a page of another
  origin, `login` types nothing and says so, naming the entry's origins (`the page is on
  https://app.example.invalid, not on the vault entry id-test's https://id.example.invalid: go to
  the page that asks you to sign in first…`), before the server is stopped or the secret read.
  With no web page open, it opens the entry's URL (an entry of several URLs, the one `url` names,
  one of its own, else refused; or its first). Under the connection's turn, the daemon:
  1. reads the entry again, its secret masked everywhere from then on;
  2. keeps this visit's session cookies (below), stops the server, and starts it again with the
     secret alone among its own: `PLAYWRIGHT_MCP_SECRETS_FILE` names a FIFO of the vault folder
     (0600) the daemon writes `FLOTTILLE_LOGIN_SECRET='<secret>'` to as the server reads it at its
     start, never a file on disk (quoted with a quote the secret does not hold; one that holds
     all three, or a line's end, is refused). The pipe is removed once the server answered;
  3. opens the page again, its address whole, its query included (a sign-on page carries the way
     back to its application there), so the form reloaded is the same sign-in; and refuses if the
     page landed on another origin (scheme, host and port) than the entry's: nothing is typed.
     The address is read as above, each time; the form is found in the main frame, whose
     address that is;
  4. looks at the form with its own call of `browser_evaluate` (the agent's stays locked), the
     same look as before (the first password field shown, the username field before it in its
     form, its submit button; each selector guarded so that a page that moved matches nothing).
     A username field and its submit with no password field, for a second, is the first step of
     a sign-in in two: the daemon types the username, sends it, and waits for the password field
     on the next page, of the entry's origin. A page of the entry's with no form at all is left
     for the entry's own page, opened in the same server, where it signs in; only the entry's own
     page without a form fails, saying so (`no password field on <host>: the page <page> shows
     no sign-in form`, the page without its query): nothing is typed, and no sign-in is claimed;
  5. checks the page's origin, types the username, checks it again, types the secret's
     **name**, which the server fills with its value (its answer shows
     `fill(process.env['FLOTTILLE_LOGIN_SECRET'])`, never the value), checks the origin once
     more, and clicks the submit: a page that moved meanwhile is never sent the form;
  6. after a failure, loads the page the form was on again (a password field is not restored);
  7. keeps the visit as it is now, stops the server and starts it again **without the secret**,
     carries the visit across, and goes back to the page the login ended on: the application the
     provider sent the browser back to.

  The secret is in no answer, event, store, log or file, and the agent never has a turn while the
  server holds it; a login dropped while it does (the call cancelled, the daemon stopping) ends
  that server before it lets the turn go, so a call queued behind the login never reaches it. An
  agent's call whose arguments hold `FLOTTILLE_LOGIN_SECRET` is refused anyway. Where a run
  could reach the browser's socket (`docs/vault.md`, "The gaps"), no browser runs, so no login
  either. **What remains** (measured, #1609): the secret is not tied to a host in
  Playwright, so a page that navigates between the origin check and the fill could still receive
  it; the window is the time of one call. A secret tied to an origin is asked upstream.
- **Several browsers, a card each** (#1718 §5). Every action of the connection, and `login`, takes
  **`session`**, Flottille's own argument (checked and removed before the server's schema check,
  as `headed`): a name of the agent's choice (lower-case letters, digits and `_`, 32 at most), each
  a browser of its own, opened at its first action; left out, the connection's first browser
  (`default`). Each session is **a Playwright MCP server of its own**, started with the same
  command and checks as the first, on its own folders, named `<connection>-<session>` (a
  connection's name has no `-`): its profile (`browsers/<connection>-<session>/profile`), its
  vault folder (its socket, its runtime and temporary folders, its output, a login's pipe) and its
  display folder (`display/browser-<connection>-<session>`). It has its own turn (its calls run one at a time, beside the other browsers'),
  its own card and its own Show and Hide (`connection.show_browser {session}`), its own idle stop
  (above, "A browser stops when unused"),
  and its own login: `login {entry, session}` restarts that session's server with the secret and
  signs in that browser alone, its profile keeping the sign-in. A connection has **four browsers
  open at once** at most, its first among them: a fifth session is refused before anything starts,
  and the refusal says to go on in one or close one; `browser_close` on a session other than the
  first ends its server too, which frees its place (the first's server stays, as Playwright keeps
  it). The connection's stop, its edit,
  its removal and the daemon's stop end every session; its removal takes their folders. Chosen
  over `browser_tabs` with `isolatedContext` inside one server: those contexts share one Chrome,
  so its mode (one Show/Hide for all), and live in its memory, so a login's restart or a switch of
  one would drop the others' pages and sign-ins.

**Its browser ends with its server.** Chrome is the server's child, launched on a pipe: it ends with
the server (stopped, idle, cut off), and the server ends with Flottille's stop of the connection
(its session of processes). One that outlived a server killed before it could tell it (found by
its profile, `--user-data-dir=<profile>`) is ended at the next stop of the connection and at the
daemon's start. A stop empties the vault folder's `tmp/` and `output/`.

**agent-browser** is the other adapter (#1792), beside Playwright MCP: the user picks one per
connection, by the command it runs. It was checked on `agent-browser` **0.43.0** and applies, as
Playwright's does, **at any version**, recognised by its name: an action it does not know comes in
off, and a newer version is a line of the review, never a pinned version the user must install.
What it costs beside Playwright MCP: **passt's `pasta`** (its browser listens on TCP ports no
token guards, which only a network namespace of its own keeps from the runs, below), and, through
that namespace, **no `*.localhost` name of the user's own servers** (Chrome tries `::1` first, and
pasta's forward resets it; measured, #1609). Playwright MCP needs Node.js and no namespace. Its MCP `agent_browser_auth_login` takes no credential
provider; its command line does (`auth login <name> --credential-provider <plugin> --item <ref>
[--url <url>]`), which resolves the secret just in time from a plugin of capability
`credential.read` (`agent-browser.plugin.v1` over stdio) declared in a trusted config file
(`--config`). So **Flottille's vault replaces agent-browser's own logins**, the default and only
way in:

- **Its own logins are off and stay off**: `agent_browser_auth_save`, `_auth_login`, `_auth_list`,
  `_auth_show`, `_auth_delete`, `agent_browser_set_credentials` (a password as an argument), its
  plugins `agent_browser_plugin_add`, `_plugin_list`, `_plugin_run`, `_plugin_show` (they run
  commands with its credential providers) and `agent_browser_with_login`, whatever the user set.
  So are `agent_browser_connect` and `agent_browser_state_load`: they bring a browser, or a
  session, that someone else controls, and a login would type into it.
- **The browser's profile is never the agent's to read** (#1326). It lasts from one browser to
  the next and keeps the sign-ins, made by hand in the shown window or through the vault, so a
  session cookie or a token of a page's storage is a credential. `agent_browser_cookies_get`,
  `_storage_get`, `_state_save` and `_state_show` are off and stay off: their answers are not
  masked to names instead, since a site's cookie is no secret Flottille knows and saved state is a
  file. So are the actions that cannot run without a file's path, which the server follows into
  the profile however the path is made (a link a run planted under a name built in a script,
  which the gate never sees, and swapped after any check): `upload`, `download`, `pdf`,
  `cookies_set_curl`, `record_start`, `record_restart`. Those whose path is optional run without
  one, a call that gives it refused: `path` and `screenshotDir` of `screenshot`, `path` of
  `wait_for_download`, `network_har_stop`, `trace_stop` and `profiler_stop`, `output` of
  `flow_save`, `baseline` of `diff_snapshot`, `baseline` and `output` of `diff_screenshot`. A
  screenshot and a download given no path go to `screenshots/` and `downloads/` of the
  connection's vault folder (`AGENT_BROWSER_SCREENSHOT_DIR`, `AGENT_BROWSER_DOWNLOAD_PATH`), out of
  every run's reach and emptied once the browser ended: agent-browser's own default is under the
  home. A small screenshot still comes back to the agent as an image. And the arguments
  agent-browser takes on every action though no schema says them are refused on each:
  `restore` and `restoreSave` (they save the cookies and storage to a file under the home),
  `caCert` (a file the server reads and trusts), `namespace` (it moves the daemon's socket, as at
  the start), `extraArgs` (any of agent-browser's options, `--restore` and `--screenshot-dir`
  among them) and `capture` (`"flow"` records the session, what a login types included, for
  `flow_save` to write under the home). Default taken, to confirm: locked outright rather than
  confined to a folder of the server's alone, which agent-browser 0.43 cannot be told to keep to
  for an upload.
- **Nothing else reaches the profile, or what a page sends** (#1326, the review of its pull
  request). `network_requests` and `network_request` are off and stay off: a request's details
  hold its headers and body, the `Authorization: Bearer` a page builds from a token in its storage,
  the `Cookie` it sends and the `Set-Cookie` it gets; not masked instead, as a cookie's value is no
  secret Flottille knows. So are `batch` and `flow_run`: `batch` runs any command of
  agent-browser's (`cookies get`, `state save`, `upload`, `get cdp-url`…), which no lock of
  Flottille's follows, and `flow_run` replays a flow, a file under the home a run can plant; off
  at the first pin alone, the user turning one on would open every lock. So are `chat`
  (agent-browser's own model, which drives agent-browser through its own command function, past
  every lock, as `batch` does), `install` (with `withDeps` it runs the package manager as root,
  through sudo) and `upgrade` (it moves the server out of 0.43.x, after which an accepted review
  makes the connection generic: no lock, no refusal of a url or a file). And `inspect` and
  `dashboard_start`, as `get_cdp_url`: DevTools and the dashboard drive the browser from a local
  port no token guards. `stream_enable` is locked too, but its lock changes nothing: 0.43.0
  streams always ("Streaming is always enabled"), so the port `stream_status` hands out is there
  whatever is set; what protects it is the browser's network namespace (above), not the lock,
  and the lock's reason says so. `network_unroute`'s `url` is a pattern, as `wait_for_url`'s, not
  an address that is opened. An `idleTimeout` is refused unless it is a number above 0: 0 keeps
  the browser alive, so the `screenshots/` and `downloads/` folders, emptied only once the browser
  ended, are never emptied. Checked on 0.43.0's own words
  (no run): `webmcp_invoke` takes `params` as an object, which the server gives agent-browser as
  JSON, never in the `@file` form its command line reads a file with, and 0.43.0's server has no
  `add_init_script` (its init scripts are the global option `--init-script <path>`, which only
  `extraArgs` and `batch` would carry, both refused).
- **A tool the adapter does not know comes in off.** The adapter lists every tool of 0.43.0's
  `tools/list --tools all`; one in none of its lists, which a 0.43 patch adds, may read what the
  locked ones read. It is off at the review it comes in with, the first pin or any later one, and
  the user may turn it on there: the review says it is new to the adapter.
  The tools that are off by design (the scripts and the files below) are off at every pin alike:
  a connection switched from agent-browser's default `core` tools to `--tools all` (same 0.43.0)
  brings `network_har_start` and `har_stop` in off, as a first pin does, never judged. Only a
  setting the user kept for an unchanged tool stays.
- **`login` is offered beside every other action**, as agent-browser's own login restricts
  nothing after it: what keeps the secret is that it never reaches the model's context (Flottille's
  own `auth login` run fills it), the masking of the outputs, and the secret given only to a page of
  its entry's own site (below). The actions that run a script in the page, which no gate can judge, are **off at
  the first pin**: `eval`, `wait_for_function`, `add_init_script`, `network_route` (which serves a
  body of its own for the page's requests). `eval`, once the user turns it on, reads the page's storage
  (`localStorage`) and the part of `document.cookie` that is not `HttpOnly`: the tokens of a site
  of the profile, which the locks above keep from every other action, so turning it on gives them
  to the agent. So are those that
  write the page's traffic, or what was typed in it, to a file, which no masking reaches:
  `network_har_start`, `network_har_stop`, `trace_start`, `trace_stop`, and `flow_save` and
  `flow_steps` (a session recorded to be saved as a flow: `open` and `tab_new` take `capture`, and
  it is saving that writes the file). Both are the user's to turn on; every other
  action is judged at the first pin, as any server's. A connection accepted with one of the first
  on (`eval`) gets `login` beside it with no new review: the review says so (`agent_browser_eval
  is on: a page script can read what login types`).
- **A `url` is a web address.** While the adapter applies, a call whose `url` argument, or any
  argument whose name starts with `url` (`url1` and `url2` of `diff_url`), is not `http` or
  `https` with a host is refused before the server sees it (`open`, `tab_new`, `pushstate`,
  `diff_url`, any action taking one): a `javascript:` or a `data:` URL runs in the page that is
  open, the login form among them, and a `file:` one reads this machine. `wait_for_url` and
  `network_route` are left out: their `url` is a pattern matched against an address, never opened.
- **Every output of the connection's tools is masked** for the vault's secrets, those of the
  entries bound to it among them, before the agent, the store or a log sees it (`docs/vault.md`),
  raw and in the forms a page shows a typed secret in: an address (a form sent with GET, encoded),
  HTML (escaped as a text, as an attribute, or with all five of `&<>"'`), JSON (escaped), and, for
  an entry with a username, `<username>:<secret>` in base64 (an `Authorization: Basic` header).
- **What stays possible**, as agent-browser's own docs leave it to its policies. Handled: a
  `javascript:` or `data:` URL (refused, above), a script-running action (off at the first pin),
  another browser or a saved session (`connect`, `state_load`, `--cdp`, `--state`: off, or
  `login` refused), a HAR or a trace (off at the first pin). Left: a page script can copy a field
  into what another action reads, a show-password toggle shows the secret on a screenshot (pixels
  are not masked), a selector can test a field's `value` attribute one guess at a time, an action
  that reads the page (`snapshot`, `get_value`, `eval`…) right after a login may see the secret in
  a form other than those masked, and **a page saved to a file** (a HAR or a trace the user
  turned on, written under the home since its path is refused) is not masked: Flottille masks what the tools answer, not the files
  the browser writes. Each call of these actions is judged by the gate, which is what stands
  against them; the user turns off what they do not want.
- **The browser is open; the secret is kept to its site.** Flottille keeps the browser to no list
  of sites: the configuration it writes holds no `allowedDomains`, so an agent opens any page, an
  administration console on another host than the entry's included, as agent-browser does by
  default. What is kept is the secret: **the vault gives an entry's secret only to a page of that
  entry's own site**, in two places. `login` signs in on the page the agent is on, as Playwright's
  does (#2028): it reads the page open (`get url`, on the session it signs in); a page of the
  origin of one of the entry's URLs is loaded again (`open`, its address whole: a listener the
  agent's page added is gone) and its address read again; a page of another origin is refused
  with nothing typed nor loaded, naming the entry's origins; with no web page open, it loads the
  entry's own URL itself; a read of the address that fails is said, never taken for no page.
  A page of the entry's without a form is left for the entry's own page, as Playwright's login
  does. agent-browser's `auth login` fills the username and the password on one page (0.43.0's
  `references/authentication.md`): a sign-in in two steps, the password asked on the next page,
  is refused with a sentence saying so, nothing typed, where Playwright's login signs in. Then it
  runs `auth login --no-navigate --url <that page>`: in that mode agent-browser checks, before it
  fills the username, before it fills the password and before it clicks submit, that the page
  open is of that URL's origin (scheme, host and port), and fails otherwise, so a page that
  redirects the login elsewhere (an open redirect, a single sign-on on another host) gets no
  secret. Its normal mode, which navigates itself, checks
  nothing after the navigation. And the daemon answers the plugin's request only for a page of
  the entry's host: agent-browser 0.43.0 sends the plugin the URL of the login (`request.url`,
  the command's `--url`), **not the address of the page open** (it asks before it navigates), so
  that check holds the request to the entry's site and the page itself is agent-browser's check
  above. The entry of a single sign-on is the provider's: its URL is the sign-on page's, and the
  agent calls `login` on the provider's page the application sent it to.
  **What the open browser accepts** (the risks the list answered): a page of the entry's site
  can send what is in it, the session's cookies included, to any host (the list blocked the
  sub-resources, WebSocket, EventSource, `sendBeacon` and WebRTC to other domains); a page an
  agent opens on any host can try to make the browser act against the entry's site with the
  signed-in session. The secret itself is typed only into a page of its site.
- **The browser can be shown, and the agent chooses at each opening.** A connection's server runs
  with the environment of a run, without `XDG_RUNTIME_DIR` nor the display variables, so its
  browser is **headless by default**, always: no setting of the connection shows it (the key
  `headed` of an older `extensions.toml` is read and ignored, as `sites` is; a connection that was
  shown is pinned for another declaration, so its review is due once more). The action that opens
  the browser, `agent_browser_open`, takes `headed` (agent-browser's own argument, a boolean):
  `false` or left out runs it headless, `true` shows it. The tool's words (`help`, the action's
  own description, and the line given with the server's instructions) say **when**: when the user
  must act in the page (sign in, a captcha) or see it; never to read a page. A call with
  `headed: true` has the adapter write `"headed": true` in the configuration file it writes and
  gives the server the session's display, **never the user's real `XDG_RUNTIME_DIR`** (it holds the
  session bus, hence the keyring, and the user's other sockets): the daemon makes a runtime folder
  of the connection's own, `$XDG_RUNTIME_DIR/flottille/display/<connection>` (mode 0700, removed
  when the browser started with it is closed), holding a hard link of the session's Wayland
  socket alone, and the server's `XDG_RUNTIME_DIR` is that folder, with `WAYLAND_DISPLAY`; `DISPLAY` is given only when
  the session has no Wayland, and `DBUS_SESSION_BUS_ADDRESS` never. That folder is the one part of
  the user's runtime folder Landlock leaves within the server's and its login's reach
  (`docs/vault.md`, "The runtime folder"); the bus's address is not given, and the rest of the
  runtime folder is denied where Landlock allows it, and is an empty folder in the server's
  private mount namespace, with its display folder alone put back in it, so no process of its
  connects to the bus by its path (`docs/vault.md`, "The runtime folder"). When the folder cannot be made
  (the filesystem refuses the hard link, the socket is not there) the browser runs headless and the
  daemon says why, in its log, in the answer of the call that asked (`Flottille: the browser is
  not shown, it runs headless: …`) and in the connection's `headless` (kept there while a call
  runs), never with the real folder, and asking again starts nothing. Headless, the server gets no
  display variable of the daemon's; **whether
  the browser is shown or not, it is never given `DBUS_SESSION_BUS_ADDRESS`**, and both the server
  and its login run get `AGENT_BROWSER_SOCKET_DIR` naming the connection's **socket folder**, the
  one folder of its vault folder (below), of a random name (`browser-<random>`, made the first
  time and found again by listing it; agent-browser puts its daemon's socket there, else under
  `$XDG_RUNTIME_DIR`, named after its session, `default`, which anyone can tell), so they reach
  the same browser, the removal of a display folder never takes a live socket, and a run does not
  reach that socket, which drives the browser with no gate (an init script, a route, the filled
  password field read). **The server, its login, its reload and `close` run agent-browser in the
  browser's network namespace** (`docs/vault.md`, "The browser's network"): agent-browser 0.43
  starts Chrome with `--remote-debugging-port=0`, so Chrome's DevTools listens on the loopback, on
  a port of its choice, with no token, and agent-browser's daemon on another port; in a network of
  their own neither is on the runs' loopback, while the browser still reaches the internet and the
  host's local servers (`localhost:<port>`) through passt's `pasta`. **Without pasta, or where the
  kernel refuses user namespaces, its server does not start** (#1792): in the runs' network a run
  that finds the port would drive it. The connection says why, and to install passt; `flottille
  doctor` says the gap. Where a run would reach its daemon's socket (no private mount namespace,
  Landlock below its ninth ABI), it does not start either, as Playwright MCP does not. The adapter keeps `get_cdp_url`, which
  says the address, off. One browser per
  connection, in the mode of the last `agent_browser_open` (any other action goes on in the mode
  that runs, and a call that asks the other mode **restarts the server and closes the browser**,
  its profile kept: the user signs in shown, the agent goes on headless). **Flottille keeps the
  profile itself**: the configuration file it writes names `profile`, a folder of the
  connection's own (`$XDG_STATE_HOME/flottille/browsers/<connection>/profile`), so the lasting
  cookies and sign-ins of one browser are the next one's whatever the user's command says
  (without it, agent-browser starts each browser on a profile of its own that is gone when it
  closes). A cookie of the browser's session (one with no `Max-Age` nor `Expires`) and the
  pages' `sessionStorage` are not kept: they are gone with the browser that closes at each
  switch, as when the user quits their own. **No other command Flottille runs reaches that
  folder** (a run, another connection's server, a project's service): it is a login's place for
  the gate and out of every confined process's reach, but the connection's server and its login
  (`docs/vault.md`, "The runtime folder"); it is removed with the connection, once its browser is
  closed, so a connection made again under the same name starts signed out. A `--profile` in the
  command, which agent-browser puts above its configuration, is the user's choice of another
  kept profile, where they chose it: Flottille neither moves nor hides it. A command with `--allowed-domains` gets none, since
  agent-browser refuses a profile beside it (a page restored before its containment is in
  place); for the same reason agent-browser refuses a call's own `allowedDomains` while the
  profile is set, so a limit to domains is the user's, in the command. The `headed` of the call reaches the server as the mode that runs: `false`
  when the browser could not be shown, so agent-browser opens the page headless instead of
  failing for want of a display. A login never shows a browser by itself, it goes on in the display folder of the
  shown browser when one runs (the running server's, else the one a stopped server left) and is
  headless otherwise, and the browser
  agent-browser's daemon runs, which outlives the command that started it (a login's or the
  server's, a reviewed server's included), keeps the folder it was started with: the next server or
  login is given that folder again, never one made again at its path, which Landlock, holding a
  folder by its inode, would keep out of the browser's reach (#1040). It is closed (`agent-browser close`, on
  that socket folder) when the server is stopped (an edit of what trust is given to, turning it off, removing it), when a call asks the other mode and when
  the daemon stops; one a daemon that died left (an update that killed it, a crash), shown or
  not, is closed the same way when the next daemon starts, before it serves any tool call (one
  whose socket folder holds anything), since the display folder it was confined with is made
  again out of its reach and it keeps the vault folder within its reach; the next start, of the
  server or of a login, starts a browser in the mode asked.
  **Showing the browser has a risk, said in the review**: with
  X11 the browser can read the keys typed in other windows and type into them (a terminal's
  included), and on some Wayland compositors a client can capture the screen and the clipboard. The daemon
  removes every display folder when it starts, under its lock, and makes the last folder of a
  connection itself, never taking one over. The folder is
  made by one function (`display.rs`), which a run that opens windows reuses. It is the
  agent's, at each call, **within what trust is given to** (the review says that the browser may be
  shown and what it risks): an agent's request to add or edit a connection sets no `headed`, and
  the call is judged by the gate as any call of the server is. **The options that can send a
  signed-in session, and the password a login types, elsewhere** are refused too, in the server's
  command or as their variables in the connection's `env`: a proxy (`--proxy`,
  `AGENT_BROWSER_PROXY`, and `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` in either case, which
  agent-browser reads as its proxy), certificate errors ignored (`--ignore-https-errors`,
  `AGENT_BROWSER_IGNORE_HTTPS_ERRORS`) or a certificate authority trusted (`--ca-cert`,
  `AGENT_BROWSER_CA_CERT`), which let a proxy read the traffic, an extension (`--extension`,
  `AGENT_BROWSER_EXTENSIONS`), another browser binary (`--executable-path`,
  `AGENT_BROWSER_EXECUTABLE_PATH`) and a script run in every page (`--init-script`,
  `AGENT_BROWSER_INIT_SCRIPTS`): through them the password would reach more than the entry's site.
  While one is set, `login` is refused, naming the option or the variable alone and saying to take
  it out, and the review says it; the server starts as the user wrote it. **The options
  agent-browser itself calls unsafe** (those its `--allowed-domains` rejects) refuse `login` the
  same way: another profile (`--profile`, `AGENT_BROWSER_PROFILE`), a saved or restored session
  (`--state`, `--restore`, `--session-name`, and their variables), a browser reached over CDP or
  found running (`--cdp`, `--auto-connect`, `AGENT_BROWSER_CDP`, `AGENT_BROWSER_AUTO_CONNECT`), a
  browser of a provider's (`-p`/`--provider`, `AGENT_BROWSER_PROVIDER`), and launch arguments of
  the command's (`--args`, `AGENT_BROWSER_ARGS`, which could carry a `--proxy-server` or another
  profile folder), a plugin registry (`--plugins`, `AGENT_BROWSER_PLUGINS`, which could replace
  Flottille's credential plugin, run with the vault's access) and a namespace (`--namespace`,
  `AGENT_BROWSER_NAMESPACE`, which puts the daemon's socket in a subfolder): `login` would type into
  a browser, a profile or a network that is not the one Flottille made. These are looked for in the
  server's command, the connection's `env`, and the environment the daemon itself started with,
  which agent-browser inherits; no configuration file of the user's is read (agent-browser reads the
  one `--config` Flottille names, and only it). **The connection's `env` never moves the browser's
  folders**: Flottille sets `AGENT_BROWSER_SOCKET_DIR`, `TMPDIR`, `XDG_CONFIG_HOME`,
  `XDG_CACHE_HOME` and `XDG_DATA_HOME` last, on every start of the server and of a command of
  agent-browser's, and removes `CHROME_CONFIG_HOME` and `BREAKPAD_DUMP_LOCATION`; and `login` is
  refused, naming the variable, while the connection's `env` names one of them or `HOME` (which
  moves where agent-browser looks for the Chrome it downloaded and where Chrome reads
  `~/.pki/nssdb`). **The server's command runs agent-browser itself**, in one of these forms
  and no other: `agent-browser`, by its name, which the system finds on the `PATH` the server is
  given; an **absolute path** that resolves (links and `..` followed) to the very file named
  `agent-browser` on that `PATH` (a relative path, a path to another file, or one whose `PATH` is
  set by the connection's `env`, is refused: the folder it is read from is not known); or a chain
  of package runners (`npx`, `bunx`, `pnpm` or `yarn` with `dlx` or `exec`) with no word but `-y`
  or `--yes` before the package, which is exactly `agent-browser` or `agent-browser@<version or
  tag>` (`npx agent-browser mcp`, `pnpm dlx agent-browser@0.43.0 mcp`, `bunx agent-browser@latest
  mcp`). A package name that ends in `agent-browser` is not it: a scope (`@someone/agent-browser`),
  a GitHub shorthand (`someone/agent-browser`), a URL, a path (`./agent-browser`), an alias
  (`agent-browser@npm:another`), a source (`agent-browser@github:…`, `@file:…`, `@git+…`) or
  any `/`, `:` or second `@` after the `@` are refused, said without echoing the spec. Anything else
  between Flottille and agent-browser could set the environment after Flottille did, so it is an
  allow list, not a list of launchers: a program before agent-browser (`env`, `envdir`, `chpst`,
  `setpriv`, `flatpak run`, a shell, `node -e`…, also inside a runner, as in `pnpm exec env -u
  AGENT_BROWSER_SOCKET_DIR agent-browser mcp`), a runner's other option (`-p`, `-c`,
  `--node-options`…), or an assignment `NAME=value` before the program is refused, said by the
  program's, the option's or the variable's name, never a value; one of the folder variables set
  that way is said as itself. The command is unwrapped as the gate unwraps a line, and only the
  words before the program are read: agent-browser's own arguments are its own. It is checked
  before the server starts (at the review, on an edit, at every start and reconnection: nothing
  runs), at the accept, and again at each login, so an edit after the user accepted the
  connection never starts it. A command that names agent-browser (a layer runs it, or a word of
  it is its name or its path, as in `setsid …/agent-browser mcp`) is checked before its first
  start too; one that does not (`node -e '…' mcp`) is refused when its server says it is
  agent-browser, before it starts with the adapter. **Its other options and variables are not
  judged** (`AGENT_BROWSER_SESSION`, `--headers`, `--engine`…): they are the user's, passed as
  written. What is not covered: the variables of the daemon's own environment that send the
  session elsewhere (a `HTTP_PROXY` of the user's session), which a run inherits too.
- **The shown browser takes neither the focus nor the pointer, when the desktop is told not to
  give them.** An agent drives a browser for the user, who works in another window: a window that
  comes to the front takes the keyboard and, on a compositor that moves the pointer to the focused
  window (Hyprland with `misc:focus_on_activate` and cursor warps), the mouse. Flottille never
  writes the user's desktop configuration, so it does two things and says the third:
  - **The browser has a window identity of its own.** The configuration the adapter writes gives the
    shown browser the launch argument `--class=flottille-browser` (`args`, beside
    `--disk-cache-size`, which every browser gets, `docs/vault.md`, "The browser's network"; a
    browser nobody sees has no window to name). Read in Chromium's source: `--class` is the switch
    `class`, which sets the window's `WM_CLASS` class on X11 and, for a browser window (not an app
    window), the `app_id` Chrome gives `xdg_toplevel` on Wayland, so `--class` is the one flag, and
    the desktop tells this browser from the user's own by that class or app id. It was not run on a
    real compositor by Flottille's tests, which never open a window.
  - **No action of agent-browser 0.43.x exists only to raise the window**: its tools (read from
    the server's own list) have no `bring_to_front`, so there is none to keep off. Three actions
    can ask Chrome to activate a window as a side effect (the binary holds the CDP calls
    `Target.activateTarget` and `Page.bringToFront`, and the actions that reach them are `tab_new`,
    `tab_switch`, `tab_close` and `window_new`, by their descriptions: not run to tell which does).
    They stay as they are, since an agent that works in several tabs needs them, and **no Chrome
    flag nor agent-browser option was found that stops the activation request**: what Chrome still
    asks, the desktop's own rule below answers.
  - **The user's own rule, which Flottille never writes** (the user's configuration, put where
    they keep their window rules), matches the class `flottille-browser`:
    - Hyprland 0.55 and later (Lua): `hl.window_rule({ match = { class = "^flottille-browser$" },
      suppress_event = "activate activatefocus", no_initial_focus = true })`. Hyprland 0.53 and
      0.54 (hyprlang): `windowrule = match:class ^(flottille-browser)$, suppress_event activate
      activatefocus` and `windowrule = match:class ^(flottille-browser)$, no_initial_focus on`.
      Before 0.53: `windowrule = suppressevent activate activatefocus, class:^(flottille-browser)$`
      and `windowrule = noinitialfocus, class:^(flottille-browser)$`. `suppress_event` answers the
      requests to activate the window (a tab switch, the page's own), and `no_initial_focus` the
      first window's opening.
    - Sway: `no_focus [app_id="flottille-browser"]`, which keeps a new window from being focused
      (it has no effect on the first window of a workspace). `focus_on_window_activation` is a
      global setting, which criteria do not scope: `none` would turn the activation off for every
      window, so the docs do not advise it; without it, a window that asks to be activated is
      marked urgent or focused by the compositor's own `focus_on_window_activation` default
      (`urgent`).
    - X11, and the other desktops: the class `flottille-browser` is the `WM_CLASS` class, for the
      window manager's own rules.
    The Hyprland lines are the wiki's forms for each version (the Lua one is the form of the
    default `hyprland.lua` of 0.56), not run by Flottille's tests either. The window's switch *Show
    the browser* says it, in a sentence that names this section.
- **Its start** gains `--config $XDG_RUNTIME_DIR/flottille/vault/<name>/agent-browser.json`,
  written by Flottille in the connection's vault folder (below), which no run reaches: a run that
  rewrote it while a login starts would have its own program run as the plugin, by a browser that
  reaches the vault. It is one plugin, `flottille`, of capability `credential.read`, run as
  `flottille vault provide <socket>`. An explicit config replaces agent-browser's discovery of the
  user's own. agent-browser reads **the first `--config`** of a command line (and never the form
  `--config=<file>`), and `AGENT_BROWSER_CONFIG` only when no `--config` is given: a configuration
  file of the user's named by `AGENT_BROWSER_CONFIG` in the connection's `env` is not read, as
  Flottille's flag comes first, and Flottille does not open it to merge them (it is the user's,
  and may hold a secret). **A `--config <file>` in the server's own command** would be read
  instead of Flottille's, whose credential provider would then be missing: while one is there,
  `login` is refused, saying why and to take it out of the command; the review says it too, and
  the server starts as before.
- **`login {entry, session?}`**, Flottille's own action: the agent names a vault entry **bound to this
  connection** (`for = "connection:<name>"`, `vault.md`), whose names `help` with `for: "login"`
  lists, never their values. **The entry may be one project's alone**: `login` reads it for the
  calling agent's project, both when the action is called and when agent-browser's credential
  provider asks for the secret, so an entry of one project is no entry for another project's
  agent (`no entry <name>`, as if the vault did not hold it), and its secret is never given to
  another project's agent. **The signed-in session is not one project's**: the connection's browser
  is one for every project's agents, so once one project's agent has signed in, another project's
  agent using the same connection browses signed in too. An entry bound to another use, or to none, is refused, naming
  its use. A name the vault does not hold (for this project) is refused with the call that asks the user to add it, `vault
  {action: "ask", name, why, url, username, for: "connection:<name>"}` (`vault.md`, "Asking the
  user for an entry").
  **The login always opens the entry's own URL**, and takes no URL of the agent's: a page of its
  choosing, even on the entry's site, could redirect the fill elsewhere (`/go?to=…`). An entry
  without a URL, or whose URL is no web address (`http` or `https` with a host), is refused (said
  in the error and in `help`): without one, agent-browser would fill the page that is open, which
  the agent chose. An entry without a username, or whose secret the keyring does not hold, is
  refused before anything runs, naming the entry and the field it lacks, which the user fills in
  Settings, Vault (#1693): agent-browser would say of the plugin's answer only that it "returned
  invalid JSON". An entry that loses its username or its secret while the login runs is refused
  when the plugin asks, and the login's error says which it lacks. **An entry bound to plain
  `http` on another machine** is refused too, naming the entry and its host, in the error and in
  the review: its password would travel in clear, and the user binds it to its `https` address
  instead. `http` on this machine (`localhost`, a loopback
  address) signs in, as a connection's secrets may go there (`vault.md`). Under the connection's
  turn, the settings and the adapter are read again: a login whose adapter no longer applies (the
  version moved after the call was routed) is refused. Flottille runs agent-browser's
  command line itself, without a shell, under the connection's one-call-at-a-time turn: the words
  of the server's command before its `mcp` (global options kept), then `--config <the file>
  auth login <entry> --credential-provider flottille --item <entry> --no-navigate --url <url>`
  (two words, as agent-browser's own help shows them; a web address never starts with `-`), after
  its own `open <url>` on the same command line ("The browser is open", above), in the
  server's folder and with its environment, so on the **same browser session and namespace** as
  the server (`AGENT_BROWSER_SESSION`, `AGENT_BROWSER_NAMESPACE`). **`session`** (optional, #1692)
  names another session of agent-browser's open in the connection's browser (a named session an
  agent opened for a second page or user): each of the login's commands then carries agent-browser's
  global `--session <session>` (its `open`, its look at the form, its `auth login` and the `open`
  after a failure), with every check above unchanged, and that session is the one signed in. A
  session is open when its daemon answers on a socket of the connection's socket folder (below),
  which agent-browser names after the session (`<session>.sock`); one that names no such session is
  refused under the connection's turn, once the browser's network is found or made (which closes a
  browser outside it, and its sessions) and before any command of the login runs, saying which
  sessions there are (`the browser of the connection <name> has no session <session>: its sessions
  are …`). Only the sockets of the socket folder itself count, where `--session` reaches. A
  `session` that starts with `-`, which agent-browser could read as an option, is refused at once.
  Without `session`, the server's own session, as before. A connection reached by a URL,
  or whose command has no `mcp`, refuses `login`. It has 120 seconds, as a call has. **Between the
  `open` and the `auth login`, Flottille looks at the sign-in form itself** (#1544): its own `--json
  eval` on the same command line runs a script that lists the page's inputs and buttons (their tag,
  type, name, id, autocomplete, label, form and whether they are shown, with a selector naming each:
  its path from `html`, one `<tag>:nth-child(<n>)` per step; it never reads what a field holds), and
  Flottille picks the first password field shown, the username or email field before it in its form
  (said so by its type, its autocomplete, its label or its name, else the text field nearest before
  the password, which may be another field of the form, a code box) and the submit button of that
  form, and passes them as `--username-selector`, `--password-selector` and `--submit-selector`. The
  page can answer in place of the script: a selector that is not such a path, or whose last step is
  not the field's tag, is no field. Each is given with a guard of its type (`[type="password"]` on
  the password's, `:not([type="password"])` on the username's, the submit's type on the button's),
  so a page that drew itself again between the look and the fill matches nothing rather than another
  field, and the secret never goes into a field whose value a snapshot shows. agent-browser's own
  search, by the names and ids it assumes, takes the first text field of the page (a search box)
  when the form's username field has none of them. A page that lacks one of them (looked at again
  for 5 seconds, as a page's script may draw its form after the load) fails the login before
  anything is asked of the vault, saying what it lacks and the page's host alone: `no password
  field on <host>` (with the page, without its query: #2028), `no username or email field before
  the password field on <host>`, `no submit button in the sign-in form on <host>`. A form in a
  frame or in a shadow root therefore says `no password field`, and a sign-in in two steps (the
  username on one page, the password on the next) says it is one, as above. A look that
  cannot run (an option of the user's refuses scripts) or does not end within 10 seconds leaves the
  search to agent-browser, as before. agent-browser asks the plugin before it looks for any field,
  and says of a plugin that failed only "exited unsuccessfully": when nothing reached the login's
  socket and the plugin left no reason, the error says that Flottille's credential plugin ended
  without asking the login for the entry, and left no reason. **A login that
  fails** (or runs out of time) is followed by Flottille's own `open <the entry's URL>`, on the same
  command line, folder, environment and session: the page is loaded afresh, so
  a secret typed into its form does not stay there (a browser does not restore a password field).
  It is Flottille's call, not an agent's, so it does not need `open` on. If it fails too, the
  login's error is still returned, masked, and says that the page could not be loaded again.
- **The plugin is Flottille.** The daemon refuses every client that descends from it, so the
  login does not go through its socket: for that run alone the daemon listens on
  `vault.sock` in the connection's **vault folder**, `$XDG_RUNTIME_DIR/flottille/vault/<name>`
  (removed when the run ends), and gives the run a **one-time token** in `vault.token` beside it
  (written once the page is loaded, temporary file and rename, removed when the run ends). A file
  and not a variable: agent-browser's session daemon, not the login's command line, starts the
  plugin, with the environment it was started with. The vault folder is in the user's runtime
  folder, which no run reaches (`docs/vault.md`, "The runtime folder"): a run of an agent that
  waits for the login cannot read the token nor reach the socket, where a folder of the user's
  under the state folder would give both to any of its processes. Only the connection's server,
  its login's commands, `agent-browser close` and the browser they start are given it (as a
  display folder is). It is **kept**: made once, never made again, not even by a daemon that
  starts after one died: agent-browser's daemon outlives the server, the login and Flottille's
  daemon, confined with the folder's inode, and is found again by its socket there (one made
  again would be out of its reach, and its browser left running). A daemon that starts removes
  what a login killed with its daemon left in it (`vault.token`, `vault.sock`, `vault.why`),
  keeping the socket folder, and the configuration and plugin socket an earlier Flottille wrote
  in the connection's state folder; the folder is removed with the connection, once its browser
  is closed. `flottille vault provide` (hidden, needs no folder of
  Flottille's) reads agent-browser's request on its standard input, sends the token and the item
  and the URL agent-browser asks for to that socket, and writes the answer on its standard output.
  agent-browser says of a plugin that failed only that it "exited unsuccessfully": the plugin also
  writes why in `vault.why` of the vault folder (temporary file and rename: a link at its name is
  replaced, never written through), and the login's error says it (masked) when the daemon did not
  refuse the request itself, read without following a link and up to 1 KiB. Each request on the
  socket is answered on its own, its question awaited 5 seconds at most, so one that says nothing
  holds no other; a request after the token was spent is refused and is not taken for why the login
  failed. The daemon answers **only** the token of the run it started, **once**, only for a URL of
  the entry's own host, and only for the entry that run is for, bound to this connection; without
  the token the plugin is refused before anything is asked. The secret goes from the keyring to the
  page's form: never to an agent, an event, a log, an error or the store, and what agent-browser
  prints is masked and framed as a third party's.

**The browser in the window** (#1691). The user sees the browsers the agents drive without any port
of the browser's (it has none), and nothing of the window reaches the page.

- **A card per browser open.** The daemon keeps, in memory, one card per connection whose browser
  an agent acted in. A card belongs to the sessions whose agents used the browser, and a session
  sees **its own tabs alone** (#1937): those an agent of its tree acted in (above, "A session's
  browser tabs close with it"), each with those agents, its children's under their own heading;
  a browser where it has none is not in its rail, and a tab of no one's is in no session's, only
  in Settings › Connections' view of the browser, which lists every tab; it goes when its
  browser closes (the agent's `browser_close`, the connection turned off or removed, its window
  closed or its idle timeout, below), with a `connection.browser` event each time it opens,
  changes or closes (`docs/protocol.md`, `connection.browsers`). Each root's line of `agent.list`
  counts those of its session (`browsers`), which another machine's ghost carries as it carries
  the rest of the line.
- **A card per tab** (#1801). Whether the agent opened another browser or another tab of the same
  one, every page it has open is seen: a card lists its browser's **tabs**, in the browser's
  order, each with its own title, address, picture and `after <action> · time`, the one the agent
  acts in marked `current`; the card's own title, address and picture are the current tab's (what
  a machine of before reads). Playwright MCP numbers its tabs by their place, which moves when one
  before closes, so each tab has an id of its own, kept while it is open: in the same look the
  daemon's own `browser_run_code_unsafe` marks each page of the context once with an id, on
  Playwright's page object itself, which lives as long as the page, and reads the marks in the
  list's order. So a tab is the same page whatever closed and opened between two looks (a
  sign-in's popup that closes itself, another that opens). Only when the marks cannot be read
  are tabs matched by their places: with as many as at the last look each is the one at its
  place, with fewer the closed ones are those whose address no tab at their place has, with more
  the new ones are past the end, where Playwright adds them. A line of the list is never dropped
  (a tab whose page crashed is listed `[crashed]` after its link, and stays a tab), so no tab
  takes another's place. A tab's picture is refreshed after an action in it (the agent's current
  tab); a tab that navigated drops the picture of its last page.
- **The daemon looks itself**, after each of the agent's actions of the server, once the agent
  has its answer and under the same turn (no other call meets it), through the server it already
  drives: `browser_tabs` with `list` (every tab's address and title, the current one marked) and
  `browser_take_screenshot` with no file name (the current tab), at once, once the page settled: its load done, then a quiet moment (300 ms
  with nothing of the page changing, two seconds at most), waited by the daemon's own
  `browser_run_code_unsafe` after the agent has its answer (#1799), with timers alone (a shown
  window minimized or covered yields no frame), five seconds at most. A picture of one colour, a
  page that has not painted yet, is taken again once a second later, and a blank one never
  replaces the card's picture. Both after an agent's action alone: the window's refresh looks at
  once. Only at a browser that runs: Chrome runs on its profile (below).
  Playwright starts a new browser at its next call, so a look, or the window's refresh, at one the
  user closed would open it again; none is sent, and no card is made of a browser that does not
  run. A tab in the background that has no picture yet (one a link opened, which Playwright MCP
  does not select) is pictured once, in the same look, by the daemon's own
  `browser_run_code_unsafe` on that page of the context (`page.context().pages()[<its place>]`,
  `screenshot` at the CSS pixels' scale): never by selecting it, so the agent's current tab, and
  where its next action goes, stay as they were. It is tried once per address: a picture that
  failed or came blank is not tried again until the tab is at another address. A picture the same as the last is no change, the daemon compares them itself. The
  full-sized picture Playwright writes to the vault folder's `output/` for the look is removed once
  the small one is made. It makes the picture a JPEG 480 pixels wide at most (about 19 KB for a
  real page) and keeps it with the card; the title and the address are masked as every output of
  the connection is (a picture's pixels are not). These calls are the daemon's, never the agent's:
  not judged, not counted, never an action that writes where the agent reads.
  `connection.refresh_browser` never waits for the turn: a call that holds it is followed by a
  look of its own, so the window's looks never pile up behind it.
- **Shown or headless, the user as the agent.** `connection.show_browser {name, shown}` (the
  card's and the view's Show and Hide) does what the agent's `headed` does: the browser is
  started again in that mode, on the session's own tab (`tab`, #1937: the one the window's session
  acts in, never another session's that the browser has current), on the session's display alone (above), and the agent's calls are
  never refused for it, before, during or after. Shown means a window exists: where none can be
  (no display), Show is refused with why, and the browser runs on as it was, even when the agent
  asked for it shown and it runs headless. The window's Show or Hide waits for the answer, and
  any answer ends the wait. Show and Hide ask nothing of a browser that does not run (the card of
  a window just closed stays until the second look, below): it ends there and then as below, and
  the answer says its browser was closed; where the processes cannot be read, nothing is changed
  and the answer says so. **Switching carries this visit**: before the server stops, the daemon
  reads the session cookies of the browser (those with no expiry, which the profile does not keep)
  with its own call of `browser_run_code_unsafe` (the agent's stays locked), keeps them **in its
  memory alone**, never in a file, gives them to the browser started again (`addCookies`), then
  opens the address it was on; the persistent cookies and the storage are the profile's, kept
  anyway; a form not sent, `sessionStorage` and the page's history do not come across, and the
  card says so (`lost`). A login carries the visit the same way across its two restarts. The
  agent's own switch carries the visit the same way. Each agent of the browser is told when the
  user shows or hides it (a delivery of kind `browser`, read with what wakes it next), and each
  conversation says it, and says it when the agent did (`connection.browser_shown`), with what
  was asked and what came of it. A switch that closed the browser and could not start it again
  says it closed: its card goes, and its agents are told (the agent whose switch it was has its
  answer).
- **Closing the shown window ends the browser for the agent too.** While a browser has a card,
  the daemon looks every 2 seconds at the processes, never at the server (a call to a browser that
  closed would start one again): Chrome is the server's child, found by its command line
  (`--user-data-dir=<the connection's profile>`, as Playwright launches it) among the descendants
  of the server's process, so that a process of a run that wrote the same words is none of it.
  The user closing the window ends Chrome and leaves Playwright's server, whose next call would
  start a new browser; an idle timeout does the same, and a server stopped (idle, turned off) takes
  Chrome with it. So the browser ended when, seen running, it runs no Chrome on two looks in a row;
  processes that cannot be read end nothing. A browser that ended shown had its window closed (by
  the user, or idle past its timeout): its server is stopped so that the next one starts headless,
  then it ends for the agents too, who are told: the user and the agent always see the same
  browser. A headless one that ended loses its card, and nobody is told. The watch stops with the
  last card. A browser never seen running is never said ended.
- **agent-browser's browser keeps its own view** (#1792), as it had it before Playwright MCP:
  one server, its browser outliving it (a server stopped for idling leaves it running, in its
  mode); the look asks `agent_browser_get_title`, `_get_url` and `_screenshot`, only while its
  own session answers on its socket with Chrome running; the sessions its agents opened
  (agent-browser's `--session`, a socket each in the socket folder) are cards of their own, with
  no tabs listed (each card is its session's one page: agent-browser 0.43 lists its tabs only
  through another action per look, `agent_browser_tab_list`, and pictures only its active one,
  so its view keeps one page per session, #1801), and no Show/Hide (the server neither knows nor switches their mode, and `connection.show_browser`
  refuses them); a switch carries the visit through `agent_browser_state_save` and `_state_load`
  (the daemon's own calls, the agent's stay locked) to a file of the vault folder, removed at
  once, at the close and at the daemon's start; the watch reads the sockets, never the server:
  a session nobody listens on two looks in a row ended, and the server's own once its daemon,
  seen running Chrome, answers with none. Nothing of Playwright's view (its cards per browser of
  the connection, its live view) changes for it, nor anything of agent-browser's for Playwright.
- **In the window**: the rail's **Browser** section, under the Agents, holds each browser of the
  session: its line once (the connection, and the session when it is not its first, `headless` or
  `shown`, its own Show/Hide, which restarts the whole browser), then **one card per tab** of the
  session's own (#1801, #1937: its title, `current` on the agent's tab while there is another,
  the picture, the address, `after click · 14:03:41`), the root's first, then each child's under a
  small heading, the child's name; the count is of the browsers where the session has a tab. **The
  address is a link** (#1937): a click opens it with the system's default handler, in the user's
  own browser, never the agent's; its hover and press fade as any link's, and its tooltip holds the
  whole address when the line cuts it. A copy button beside it puts the address on the clipboard
  (a toast says "Copied"). For a browser of another machine, its tooltip says "on <machine>", and
  the address is that machine's, as a link an agent shows there is (`docs/remote.md`, "Tunnels"):
  a `localhost` one opens through a tunnel to the machine the browser runs on, whichever machine
  the page shows (a child's on a third one included), one of the web as it is. A browser unfolds when it opens and
  folds away when it closes, a tab's card the same as the agent opens or closes it (the cards
  after it sliding), the `current` mark fades from tab to tab, a new picture cross-fades over the
  old, the words fade from one to the next. A tab's picture opens its larger view, **of that tab**
  whichever the agent acts in, the kit's large dialog, **live** (below): the address with a lock, the state,
  Show or Hide, the page itself, and a footer line that says what acts in the page (and what the
  last switch did not carry). The
  session's sidebar row has a globe on its second line while one is open, with the count when
  there are more, unfolding in width so the row's height never changes. **Machines are one**: a
  session of another machine shows the same section, read from that machine as the rest of its
  page is, the pictures coming over the link; Show opens the window on the screen of the machine
  the browser runs on. A child of the session on another machine has its cards in its root's rail,
  read there through the page's link to that launch (as its requests are, #1696), its Show and
  Hide asked there. Its root's sidebar globe counts it as a child of the same machine (#1716): the
  root's machine keeps a ghost of each child it launched elsewhere (`docs/remote.md`, `ghost`), and
  the root's line adds the `browsers` of their lines there.

**The live view** (#1734). The larger view is the page itself, as it is now, and the user acts in
it, as the agent does.

- **A helper of Flottille's, on the socket Playwright MCP already binds.** While a window reads
  the view (`connection.browser_frame`, `docs/protocol.md`), the daemon runs a small script of its
  own (`live.js`, written to the browser's vault folder at each start) with the program that runs
  the browser's Playwright MCP (its Node, found among the server's processes by the path of
  `@playwright/mcp` it runs, which also gives the user's own `playwright-core`), in the server's
  environment (never the connection's secrets) and confined as the server is: Landlock with its
  vault folder (and its display folder when shown) and its profile, its own session of
  processes. It connects with `chromium.connect` to the socket Playwright MCP binds in that vault
  folder (`$XDG_RUNTIME_DIR/playwright/browser/browser-<id>.sock`): **no new port and no new
  socket**, and nothing a run reaches (`docs/vault.md`, "The gaps"). Its input and output are
  pipes of the daemon's alone. It disconnects when nobody read the view for ten seconds, when the
  view closes, and with the browser; the browser stays the agent's.
- **Frames only when the page changes.** It runs Playwright's `page.screencast` on the page the
  view shows: the tab the window asked (`tab`, #1801), found by its address (the one at its place
  among the context's pages when several have it) and then held by the helper as a page object,
  else the last one opened. The user's input in that view plays in the page held, never in one
  found again by a place, which a tab closing meanwhile would shift; once that page closed, it
  plays nowhere. The page's dialog and file chooser are those of the page held. Watching a tab
  and acting in it never select it: Playwright MCP's current tab, where the agent's next action
  goes, stays the agent's. A stream shows one tab: while a window views one tab, another window
  asking another tab of the same browser waits until the first closes its view. The screencast sends a JPEG when the page changes and nothing while
  it does not (an idle page: none; a field's blinking caret: two a second). The daemon keeps the
  newest in memory, never in the store nor in an event, and sends **ten a second at most**, the
  newest of those that came: a property of the stream, the same for a window on this machine and
  on another, which reads the same method through its link (Machines are one). Measured: typing
  about 10 frames a second, 240 KiB/s; an animation 60 a second, capped to 10, about 2.3 Mbit/s.
- **Sharp once still.** A headless browser draws its pages at twice their size
  (`contextOptions.deviceScaleFactor` 2 in the configuration Flottille writes; the agent's
  screenshots stay in CSS pixels, Playwright MCP's default). The screencast's frames are CSS
  pixels; once the page settles (no frame for 300 ms) the helper takes one
  `page.screenshot({scale: 'device'})`, which replaces the last frame: the still page is sharp. A
  shown browser is drawn at the screen's own scale.
- **At the view's size.** The page's viewport follows the view's box (`setViewportSize`: the page
  is not loaded again, its `resize` handlers run). The agent then works at that size too, while
  the view is open: when the last window watching it closes (or its stream ends unread), the page
  (each tab a view resized, the daemon keeping which, even those of a helper that was ended
  since) gets back the size it had before the first view, under
  the browser's turn as any input of the view's. The daemon keeps that size per browser, so a helper that was ended, or a view opened
  while the last one's restore waits for the turn (it starts a stream of its own at once), never
  makes the view's size the page's own.
- **Its start.** The helper is run only by a process of the server's that runs
  `@playwright/mcp`; none found, the view says so. A helper that fails to start is started again
  after 1, 2, 4… seconds, 30 at most, the view saying why meanwhile and keeping the card's
  picture. A Playwright with no `page.screencast` is said so; no version is required, the user's
  install is what runs.
- **The user acts in it.** A press, a release, a move of the mouse, the wheel, a key and a paste
  on the picture go to the same page (`page.mouse`, `page.keyboard`, a paste as `insertText` of
  the clipboard's text), the point mapped to the page's CSS pixels. Each waits behind the
  browser's turn, as a call of the agent's does: during an agent's call or a vault login, the
  user's input waits, and a login never meets it. The turn is held until the helper says the input
  played; one that did not within 5 seconds (a page that does not take it) ends the helper there
  and then, the turn still held, and every input carries that deadline, past which the helper
  drops it: nothing ever plays later under the agent's call or a login, and the view starts again
  at its next read. Measured: a click shows in the next frame within
  40 ms, a key within 25 ms. A `viewer` device sends none (its role). The helper has **no verb that
  runs code**: it carries coordinates, a button, a key's name and text; the daemon builds each
  verb from what the window said, checked, and anything else is refused.
- **What the frames do not show.** A dialog the page opens (`alert`, `confirm`, `prompt`) is not
  drawn by Chrome in the frames, and while it is open Playwright MCP refuses every tool of the
  agent's: the view shows it over the top of the page, its words masked, with OK (and Cancel, and
  the prompt's field), and the answer goes back at once, never behind the turn; the input that
  opened it counts as played. Answered by the agent (`browser_handle_dialog`) or left with its
  page, it leaves the view, and the page takes input again; until then the page is given no other
  input (the one that opened it stays stuck in the page until it is answered). A long text is
  typed 20 characters at a time, each part under the turn and its own deadline, so that none
  outlasts it; a part that opens a dialog stops the rest (the characters of it after its Enter
  play once the dialog is answered). A
  file chooser the user opens in the view is cancelled by the daemon's own `browser_file_upload`
  with no file: the view offers no file of the user's disk (an agent's upload goes through the
  daemon's checks and the gate, above). A `<select>`'s
  list, a date picker and a native tooltip are not in the frames either: a `<select>` is left to
  the keys (focused, its options are chosen with the arrow keys), never drawn by the view.
- **A frame cannot be masked.** As the card's picture, a frame shows the page as it is: a secret
  a page displays is in it. Frames go nowhere but to the window that reads them.

**Examples.** The first two are invented; the others are public programs, the first cases of
0.3.

- **A personal memory server**, `almanac`, and **a notes server**, `jotter`: `search` and `read` are
  set to **passes**, `write` and `link` stay **judged**. A token is a vault entry, put in the
  server's environment. Given to every project's agents, since they are the user's own.
- **`playwright-mcp`** (microsoft/playwright-mcp, a browser for agents): its `browser_evaluate`
  runs arbitrary script in the page, which no gate can judge, so it is **off** (its adapter keeps
  it so, "Adapters"); a limit on `url` names the addresses its `browser_navigate` may reach (the
  exact values listed); the other actions stay **judged**.
- **`agent-desktop mcp`** (vercel-labs/agent-desktop, driving the desktop through AT-SPI on Linux,
  its tools named `desktop_click`, `desktop_snapshot`…): the most powerful kind, since it acts in
  every application the user has open. It is declared without `--headed` (that flag, a global one
  of the command, allows physical input), every action is set to **asked**, and a limit on `app`
  names the applications it may act on.

**Builds**: nothing of the frame that Specs (0.2) does not build (settings, tools given by an
extension, data, screens). It lands in 0.3 (milestone "Connections"). The MCP client is `rmcp`'s, which the tests already use (the daemon's
dependency gains the client features it needs, said in the pull request), the server process is the
daemon's own spawn, and the tests run a small fake MCP server
on stdio with scripted behaviour, never a real one.

### Judge

As it is today (`design.md` §7.1), nothing of its behaviour changed, moved into the frame last
("The last step").

- **Slot**: the judge, `[judge]` of `providers.toml`, `judge = "none"` for off (decision 3).
- **Place**: the first section of Settings' Approvals tab ("In the window").
- **Guidance**: `judge.md`, the fixed text `judge-base.md`, 4,000 characters.
- **Call**: the judgement, `{"verdict": "allow" | "ask", "reason"}`, 30 seconds; any failure asks.
- **Trigger**: Decide, at the gate, for a call to judge in Auto. The mode's control is the core's;
  it asks the registry whether an active extension decides. With none, Auto is shown unavailable
  (decision 1).

### Handbook (later)

The project's description of its software as it is, kept by its specs. Listed so that the frame
does not forbid it: a `handbook` tool, an agent it launches (the first read, the catching up),
triggers on a spec Done and a merge Flottille did not make, its data, the project's Handbook tab.

## The last step: moving the judge into the frame

One pull request, daemon only, **a pure refactor**: the same protocol, the same events, the same
files written the same way, the same texts, the same window. **Its existing tests are the proof.**
By then calls, slots and guidance exist, written for the compaction from the judge's code; the
judge leaves its own copies and uses them.

| From | To |
|---|---|
| `judge.rs`: `ask`, `session`, `as_agent`, `Group` | the core's calls |
| `judge.rs`: `own`, `check`, `instructions_with`, `WRITING`, `call` (`judge.show`, `.set`, `.reset`), `show`, `announce` | the core's guidance, given the judge's (the refusal texts word for word) |
| `providers.rs`: `pick_judge`, `SMALLEST`, `PICKED`, `chose_none`; `Daemon::judge_chose_none` | the core's slots; the judge's storage (`[judge]`, `judge = "none"`, the comment above a picked judge, `provider.judge_changed`) stays the judge's |
| `judge::mode` | `tree.rs`: it is the tree's |
| `judge::WHOLE_CHARS` | `gate.rs`: it is what the gate refuses above |
| `mcp.rs`: `(Class::Judge, Auto)` calling `judge::chosen` then `judge::judge` | the registry's Decide: the active extension that decides, or none, and then Auto asks as Ask does |
| `daemon.rs`: `judge.*` routed to `judge::call` | `<name>.*` routed to the guidance of the extension of that name |
| what is left of `judge.rs`, `roles/judge-base.md`, `roles/judge.md` | `extensions/judge/` |

**What proves nothing changed**: `crates/flottille/tests/judge.rs`, `approvals.rs`, `mcp.rs`,
`session_read.rs` and the window's tests pass untouched; the unit tests that move with their code
keep their bodies but for `use` lines. The edges that no test holds yet (`judge.show`'s answers,
`providers.toml` after a pick and after "No judge", `judge.changed` and
`provider.judge_changed`, a judgement's record in `agent.tool_served` and in a request, the
developer log's lines) get a test first, seen to pass on `dev`, then kept green through the move.
New: `the_judge_is_declared_with_its_slot_guidance_call_and_decider`,
`with_no_extension_that_decides_auto_asks_like_ask`, and the scan of the core loses its exception.

## The order of the work

1. This note.
2. **Specs**, S1 to S6, each usable alone. It builds the frame as it needs it.
3. **The compaction as an extension**: #308 stays core; #309 and #320 are rewritten into the frame
   (slots, guidance, calls, its triggers, the handoff in the core).
4. **Review and the cold read**: agents an extension launches, the depth exception.
5. **Connections** (0.3): it asks nothing of the frame that Specs did not build (settings, tools
   given by an extension, data, screens), and lands after Specs (0.2) has built it.
6. **The judge moved into the frame**, a pure refactor.
7. **Handbook.**

Remote reads an extension's settings in `extension.list` and its results in events, as the window
does; nothing more is asked of the frame by this note.

**Why the judge comes last**, where the first version of this note put it first: build new value
first, rather than a refactor the user cannot see; prove the frame on the feature that needs most
of it (Specs needs a project scope, tools, data, screens and triggers, which the judge needs none
of); and no risk to the judge, which works, while the frame is still moving. The price is the
judge's code written a second time for the compaction until the last step removes its copy.

## Decisions taken

### 2026-11-03

The maintainer's answers.

1. **Auto with the judge off: shown unavailable** (`Segmented`'s `.unavailable`, faded, with one
   line saying the judge is off and a link to the judge's settings, Approvals). A session already in Auto when
   the judge is turned off goes on asking as Ask until the user picks another mode, its mode kept.
2. **The extensions other than the judge are off by default.** Once the user turns one on, its
   slots are picked. #309 had the compactor picked with no gesture of the user: this asks for one
   click first.
3. **The judge keeps its files:** `[judge]` in `providers.toml` and `judge.md`. The new extensions
   use `extensions.toml`.
4. **No "Extensions" tab, no dialog, no list to open.** Each extension's settings are natively in
   its own tab; its switch is at the top; off, the tab shows the switch and one line. *Replaced on
   2026-11-10 by decision 23: no tab of its own, a row of Features.*
5. **#308's limit on tool results** is a "Tool results" section at the end of the Providers tab.
   *Since 2026-11-10: "Long tool results", a section of the Agents tab (decision 23).*
6. **Per project: on everywhere, off where the user says so**, once on globally.
7. **The order**: Specs first, building the frame; the compaction; Review and the cold read; the
   judge last, as a pure refactor; the handbook. ("The order of the work".)
8. **An extension gives tools, not roles.** No "spec session": a root with the `spec` tool.
9. **The three spec modes are in the base**, not later.
10. **Ready and Draft are the user's gestures only**, enabled only with no open question; the lock
    is the gate's in every mode, Full included.
11. **A spec's language** is a project setting, by default the user's. **Not in v1**: splitting a
    spec, an automatic development at Ready.
12. **Review is a pilot with passes and a verifier**, under the narrow depth exception; launched by
    `/review`, the `review` tool, a pull request opened and the command line, never a button; it
    blocks nothing; two rounds at most.

### 2026-11-07

The maintainer's answers on Connections.

13. **Third-party tools run beside the daemon, never in it.** "A plugin of a third party" stays
    refused; **Connections** is Flottille's own extension that lets the user declare an MCP server
    of theirs, trusted as a CLI they installed. The gate controls what is asked of it, not what it
    does.
14. **The daemon is the MCP client; agents never talk to a server.** A connection is **one**
    Flottille tool with an `action`, so that its cost is about one tool line: a short pinned
    description with the enabled actions' names, `help` for an action's schema, results capped,
    masked and recorded like any other.
15. **No manual classification.** Every call of a connection is judged (Auto) or asked (Ask) by
    default, from the moment it is added (decision 16). **Passes** is an optional shortcut for an action that only reads; **asked** is for one
    the judge cannot read.
16. **Pinning.** The server's version, its actions and their descriptions are recorded, and they
    are third-party text put in the agent's context, which is why they are pinned. Replaced on
    2026-11-13 by the maintainer (#851): **added = accepted**, the daemon pins what a server
    announces as the connection is added or its declaration edited, every action judged, and the
    review stays to set them; **a new version alone passes** (the pin moves, the inbox says it)
    when the instructions and every action are the same; **anything else agents read changed cuts
    the connection off** until the user reviews the diff, the settings of unchanged actions kept
    and a new or changed action judged. Before, the first review was a step the user had to do
    before an agent had the tool, and each version cut the connection off. The same day, the
    maintainer decided that a connection added while the extension or the connection was off is
    pinned the same way when it is turned on, and that an edit never pins a change the user has
    not read.
17. **A server's secrets come from the vault** into its environment; the agent never sees them.
18. **App-wide, off by default.** A connection is declared once, in the user's configuration, and
    has its own switch; on, it is given to every agent of every project. There is no project-level
    declaration and no per-project switch for now ("a connection for one project only" is an open
    question). The declaration is the user's alone, never an agent's.
19. **Any MCP server.** Connections is generic: nothing in it is shaped around one server, and the
    examples are only examples. It lands in 0.3, after Specs (0.2) has built the frame.
20. **A server's `instructions` are pinned with its actions,** a change cuts the connection off, and
    they are given by `help`, never put in the agent's context by default.

### 2026-11-09

21. **A connection may reach an `https://` URL**, not only a command or a loopback URL, over
    Streamable HTTP. Its `headers` name vault entries, as `env` does: read by the daemon, masked,
    never shown to an agent. Only the user's own declaration holds one. A plain `http://` URL stays
    loopback only.
22. **A connection may leave projects out**: `except = ["<project>", …]`, by project name. An agent
    of an excepted project does not get the tool, and its calls are refused as unknown. A
    connection for one project only stays an open question.

### 2026-11-10

The maintainer's validation of the window's redesign (`design.md` §10).

23. **Settings in tabs by subject, an extension a row of Features.** Agents, Approvals, Features,
    Vault, General, and Usage the sixth and last; a project's settings in Repositories,
    Workspaces, Tasks, Instructions, Features. An extension the user turns on or off is a row of
    Features opening its page, never a tab; the judge is the Approvals tab's first section.
24. **One pattern per thing**: one model choice everywhere (`ModelChoice`); a feature's page
    starts with its switch labelled with what it does, its sentence and its usage line; a project
    overrides a value with `As in Settings` first. "Providers" keeps its name.
25. **Review's words**: Review changes, What it checks, The spec, Bugs, Project rules, Security,
    Checking the findings, What every reviewer is told; no pilot, pass or verifier on screen.
26. **A guidance per check of Review**, optional and empty by default, folded under each check
    ("Instructions for this check"), read after the shared guidance by that check's agent only.
27. **Specs' default mode for a spec from a ticket** (#687): Kept in Flottille (Internal) by
    default, or Written to the ticket; "Write the spec" starts at once, "Write the spec as…" is
    the manual exception.

## Open questions

1. **Who reaches a review's agents.** Built as proposed below (#338), to confirm with the
   maintainer. They are children of the reviewed session, which today could
   read, write to and stop its children with the `agent_*` tools, and would hold their requests.
   Proposed, the simpler and reversible choice: the session's `agent_*` tools do not reach them (a
   change does not steer its own review; the session sees the review through its deliveries and
   the folded line), and a call of theirs held by the gate goes to the user, as a root's does,
   rather than to the session or the pilot. To confirm with the Review issue.
2. **A browser of Flottille's own for Firefox.** Connections can carry an existing browser server,
   but the ones that exist drive Chromium. Flottille could have its own: a WebExtension in the
   user's own Firefox, which sends synthetic events and hands the tab back to the user for what
   only they do (a login, a second factor, a payment), or WebDriver BiDi driving a dedicated
   profile. Not decided, and not designed here: it would be an extension, not a connection, since
   Flottille's code would drive the browser.
3. **Data moving between tools.** What an agent reads from one connection (personal data from a
   memory server, given to every project) it may write elsewhere: a public repository, a ticket,
   another connection. The gate judges each call on its own, not where the data in it came from, so
   nothing today follows data from where it was read to where it is written. Not designed here.
4. **A connection for one project only.** App-wide is the first version (decision 18), with
   projects left out by `except` (decision 22). A server
   that should reach one project's agents, for instance a desktop-control server wanted in one
   project, would need a declaration or a switch per project, and a rule for the pin, the vault
   entries and the server's life when it is. Possible later, not decided.

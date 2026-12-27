# Memory

Written for #938 from #677 and the maintainer's
decisions of 2026-11-09, 2026-11-15 and 2026-12-14 (three rounds that day: before and after the
maintainer read the first version of this note, then the memory writer). It is the GitHub milestone
`v0.6 - Memory`. What the maintainer decided is under "Decided"; every other choice is a default,
numbered **D1** to **D20** in "Defaults to confirm" so that an answer can name it, and marked
**(D<n>, to confirm)** where the details say it; what this note does not settle is in "Open
questions", at the end.

## What it is for

Every session Flottille runs starts from its brief alone: bare mode turns the agents' own memory
off (`agents.md`, "Bare mode for Claude": `CLAUDE_CODE_DISABLE_AUTO_MEMORY`; Codex's
`features.memories=false`), and what a session learned leaves with it. The code and git say
**what** is there; they do not say **when** a piece of work was done, **why** it was done that
way, what was tried and set aside, or what the user said once and should not have to say again.

The memory keeps that: **the memory of the work, detailed and dated**, in Flottille's own store,
and on its own: nobody has to approve what goes in.

- **Flottille records most of it itself**, from what it already sees (sessions and their reports,
  pull requests opened and merged, tickets closed, the user's answers and refusals), with no agent
  and no token spent.
- **An agent notes the one thing Flottille cannot see: the why**: a decision with its reason and
  what was set aside, a lesson learned the hard way, a preference the user stated. It notes in one
  short call and goes on.
- **A memory writer files the notes**: an agent Flottille runs in the background, which picks the
  type, searches what the memory already holds of the same thing, and **updates that entry rather
  than adding a second one**.
- **Each entry is of a type, and types are data**: each says when to use it, so an agent picks the
  right one by reading it.
- **What is about the user follows them**: their preferences, how they work, lessons that hold
  anywhere live in the hub, tied to their account, and reach every machine. A project's memory
  never leaves the machines that run it.
- **A session is given a few solid lines at its start** and recalls the rest when it needs it, by
  date, ticket, pull request, file or words.
- **The user sees all of it in the window**, and corrects, moves or removes what is wrong.

Four cases it serves (invented):

1. **The next session knows what happened.** On Monday a session merged the retry of uploads and
   chose a fixed backoff over an exponential one, because the storage API rate-limits per minute.
   On Thursday a new session is asked to make uploads faster. Its start says the retry was merged
   on Monday; it recalls "backoff", finds the decision with its reason, and does not undo it.
2. **The user asks "when did we…, and why".** "When did the login start using the new token
   format, and why did we not keep both?" The user searches the project's memory in the window (or
   `flottille memory list --words "token format"`) and finds the merge, its date, the session that
   did it and the decision with its reason, each leading to its source.
3. **A lesson is not learned twice, nor written twice.** A worker loses an hour on a test that
   fails only when the fake programs are not built first, and writes it down. A week later another
   worker hits the same failure and notes it: the memory writer finds the lesson that exists, and
   adds "seen again, also with the release build" to that one.
4. **The user says a thing once.** In one project the user tells a session "never squash my
   commits by hand, I squash at the merge". The agent notes it; the memory writer sees it is about
   the user, not the project, and files it as a global preference, worded for any project. It goes
   to the hub; a week later
   a session of another project, on the user's other machine, is given it at its start.

## Decided (maintainer)

1. **The memory of the work, detailed** (2026-11-09, #677): what was done, **when** (dates matter
   a great deal) and **why**, which is lost today once a session ends.
2. **One memory, not two** (2026-11-15, #938; it replaced a first answer of the same day that asked
   for two). Every entry is tagged with its **scope**, `global` or `project`. A session reads its
   project's entries and the global ones; a global entry names nothing of any project.
3. **Flottille works without any outside memory tool** (2026-12-14). The memory is Flottille's own,
   with its own storage, tied to no outside tool. It may take from one whatever fits, up to all of
   it, as ideas and shapes, and does here ("Types", "The memory writer"). A user may still plug
   a memory server in as a connection, as any MCP server (`extensions.md`, "Connections"); the
   memory neither reads nor writes it, and neither depends on the other.
4. **The app's own base memory** (2026-12-14, #1895). 0.6's memory is built for Flottille's sessions
   as they are, not for the bot of 0.7 and not aimed at it. 0.7 may take it as it is, improve it or
   change it; nothing here is shaped for it.
5. **Part of the core, not an extension** (2026-12-14). On by default; the user turns it off,
   globally or in a project, in Settings. No extension machinery, no row of Features ("In the
   core").
6. **Autonomous: the user validates nothing** (2026-12-14). No ask, no card in the inbox, no entry
   waiting for the user. Entries are of **types defined as data**, each saying when to use it; the
   writer **searches before writing and updates the existing entry when it is the same thing**;
   entries are **linked** to each other and to their sources; a replaced decision is marked
   replaced and the new one cites it. The check is made **at write time**, never by a later merge.
   **The scope is decided by the writer**, by a rule of its guide (decision 10; since decision 12,
   the memory writer's guide). The user still
   corrects, moves or removes anything in the window.
7. **Agents' entries as proposed** (2026-12-14): `decision`, `lesson`, `preference`, a cap per
   session, no edit of another's entry but by the update-the-same-thing rule; since decision 12,
   filed by the memory writer from the agents' notes ("Who writes").
8. **A light start digest** (2026-12-14): a few lines, only what is solid (what Flottille recorded
   and entries standing as written, nothing the user corrected away), never a guess said as a fact,
   so that no session is steered wrong from its start. Children get none and recall.
9. **Retention is a setting** (2026-12-14): recorded entries 365 days, written ones until removed,
   and the caps, all in the memory's tab of Settings.
10. **Local first, the user's part in the hub** (2026-12-14). The memory works fully on one machine.
    With a hub, the **global** entries (about the user, naming no project: their preferences, how
    they work, general lessons) live in the hub, tied to the user's account, and follow them across
    machines. **A project's memory never goes to the hub**: it stays on the machine or machines
    that run the project. The writer's guide says what goes where; the clean check enforces it at
    write time ("Global or project", "Machines and the hub").
11. **A long session is not told of new entries** (2026-12-14): the user keeps many sessions open,
    and waking them all would be violent. A session recalls what it needs.
12. **Agents note, a memory writer files** (2026-12-14). A session's agent never searches nor writes
    an entry: it calls `memory note {text, why?, sources?}`, answered at once, and goes on. The
    daemon hands the notes to the **memory writer**, an agent Flottille runs in the background (not
    named to the session, no conversation of its own shown), bare as every agent, with only the
    memory's tools, which picks the type, searches first, updates the same entry, links or writes
    a new one, and decides global or project by the rule, the clean check still enforced. The notes
    of one turn are filed together at its end, one run per batch. Its **provider, model and effort
    are the memory's own settings**, chosen as the judge's and the compactor's are, never borrowed.
    Its cost is a part of its own in the Usage tab, "Memory writer". `recall`, `show` and `types`
    stay a session's tools; `write` and what goes with it are the writer's alone. A note is never
    lost when the writer cannot run. Recorded facts still need no model ("Who writes", "The memory
    writer").

## Defaults to confirm

Each is said again, with its reasons, in the section named.

| | Default | Where |
|---|---|---|
| D1 | A project's entries are numbered `M-<n>` on their machine; a global entry, made on any machine, is `G-` and 8 random characters | "Entries" |
| D2 | Flottille records five kinds: `session`, `pull`, `ticket`, `request` (what the user denied, or allowed against the strong warning) and `answer` (the user's answer to an `ask`); nothing else | "Types" |
| D3 | The built-in types are those of "Types"; the user adds, edits and retires types in Settings; the memory writer may define a type when none fits, 20 such types at most, each saying when to use it | "Types" |
| D4 | A note holds a text (2,000 characters), a why (1,000) and sources; **20 notes per agent and per session**, roots and children alike, but what the user asks to be kept (#2123); a bot's are not counted; the writer files **10 entries** (new or updated) per batch at most, the rest at the next | "Who writes", "The memory writer" |
| D5 | A decision or a preference is the user's only when the writer quotes the user's own words, found by the daemon in a message of the noting agent's session | "Who writes" |
| D6 | The candidates of "the same thing" are found by the daemon at each `write` of the writer: the same type and scope, and the words of the title (FTS5) or the same sources; the writer judges them | "The memory writer" |
| D7 | The writer updates an entry it filed; one the user wrote or corrected it never updates, it links a new one to it | "The memory writer" |
| D8 | A session's `note`, `recall`, `show` and `types` are harmless in every mode; only `note` is refused, in a **Read only** routine | "Who writes" |
| D9 | The clean check (names, repositories, paths, branches, numbers, commits, hosts, vault entries, each project's `private` words) refuses a global write, from the writer or the user alike, saying why | "Global or project" |
| D10 | The digest: at most **600 tokens**, about 15 lines: global preferences, then this place, then the last 7 days recorded; a setting, 0 to 1,500 | "The digest" |
| D11 | `recall` reads the project's entries and the global ones by default, by words (SQLite's FTS5), dates, ticket, pull request, file, type or session; no search by meaning | "Recall" |
| D12 | Stale is read from git at each read (cached per tip of the base), never stored, never a removal | "Stale and wrong entries" |
| D13 | Every memory text reaches an agent as escaped data in a `<flottille_memory>` block; outside text is marked; the gate and the judge read none of it | "Text from outside" |
| D14 | A removal by the user is a deletion, not a mark; an update keeps the text it replaced as a revision | "Stale and wrong entries" |
| D15 | When it is first on (the first start of 0.6), the last **30 days** are filled in from the store, with no agent | "On, off, and the first start" |
| D16 | The hub keeps each global entry as one sealed copy, at most 1,000 entries and 8 KiB each, and a removal as a tombstone | "Machines and the hub" |
| D17 | The digest is a part of its own, **Memory**, in the Usage tab's "Where the tokens go", and `memory` a word of `tuning` | "What it costs" |
| D18 | A writer's run: one process per batch, at a turn's end, one batch at a time per project (two projects at most side by side), 5 minutes at most, its instructions fixed | "The memory writer" |
| D19 | The writer's model, unset, is picked as the judge's is (the smallest of the first provider ready), written once and said once | "The memory writer" |
| D20 | A failed batch holds no other and is tried again at the project's next batch or a while later, then, after three failures, waits for the writer's settings to change or its provider to be ready; the tab says it, with File now | "The memory writer" |

## Words

| Word | Meaning |
|---|---|
| Entry | One dated record of the memory, of one type and one scope, tied to its sources and linked to other entries. |
| Type | What an entry is, defined as data: a name, when to use it, who may write it, its fields. |
| Scope | `project` (one project's, kept on the machines that run it) or `global` (about the user, naming no project, kept in the hub when there is one). |
| Recorded | An entry Flottille writes itself from what it saw: no agent, no token. Always of a project. |
| Note | What a session's agent hands the memory: a text, a why, sources. Not an entry: the writer files it. |
| Memory writer | The agent Flottille runs in the background to file the notes into entries. |
| Written | An entry the memory writer filed from notes, or the user wrote. |
| Update | A change to an entry that is the same thing as what the writer was about to add: the entry keeps its id, the text it had is kept as a revision. |
| Link | A named relation between two entries (`replaces`, `related`) or between an entry and a source. |
| Source | What an entry is about or comes from: a session, a pull request, a ticket, a commit, a file, a message of the user. |
| Digest | The few lines of the memory a session is given at its start. |
| Recall | An agent's read of the memory, on demand. |
| Stale | An entry whose files changed since it was written: what it says may no longer hold. |

## In the core

The memory is part of Flottille's core (decision 5), as the tree and the gate are: its tables in the
store's own migrations (`memory_types`, `memory_entries`, `memory_revisions`, `memory_links`,
`memory_sources`, `memory_notes`, the FTS5 index `memory_words`), its module in the daemon, its tool
in the agents' lists, its tab in Settings. It is **on by default**:

- **Globally**: a switch at the top of the memory's tab of Settings, "Keep the memory of the work".
- **Per project**: a switch in the project's settings, shown while it is on globally; off there,
  that project records nothing, its agents get no tool and no digest, and read nothing, the global
  entries included.

**Off** (globally or in a project) stops what would start: no entry recorded, no digest, no
`memory` tool in any list (the lists change as "When the tools change" says, `tools.md`), no tab
of the project. A recall running ends as it would. Notes not filed yet stay, filed once it is on
again. The entries stay in the store, untouched, and
come back when it is turned on again; what happened while it was off is not recorded later. Off
globally, a machine also stops writing to the hub and reading from it; what the hub keeps is left
there for the user's other machines.

## Types

Entries are typed, and **types are data** (decision 6): a row of `memory_types`, never a list in the
code. The writer is given them with their sentences, and chooses by reading what each is for, as an
agent chooses among a project's skills.

A type holds:

| Field | |
|---|---|
| `name` | Lower-case, one word or words joined by `_`: `decision`. |
| `when` | One or two sentences: what it is for and when to use it. It is what the agent reads. |
| `writers` | `flottille` (recorded only), `agents` (filed by the memory writer from agents' notes, and the user), or `user`. |
| `scopes` | `project`, `global`, or both. |
| `fields` | Its fields beyond the common ones, each required or not: `why` and `set_aside` for a decision, `user_said` for a preference. |
| `by` | `built-in`, `user`, or `writer` (and the run that defined it). |
| `retired` | A retired type takes no new entry; its entries stay. |

**The built-in types**, which the user may edit (their sentence, never their name or writers) but
not remove:

| Type | Writers | Scopes | When to use it |
|---|---|---|---|
| `session` | flottille | project | A root session started, reported, ended or failed. |
| `pull` | flottille | project | A pull request of the project was opened, merged or closed unmerged. |
| `ticket` | flottille | project | A ticket of the project was closed or reopened. |
| `request` | flottille | project | The user denied a call of the gate, or allowed one against the strong warning. |
| `answer` | flottille | project | The user answered an `ask`. |
| `decision` | agents | both | A choice that engages what follows, with why and what was set aside. A decision that changes an earlier one replaces it. |
| `lesson` | agents | both | Something true and not obvious, learned by doing: a failure and its cause, a limit, a trap of the code or of a tool. |
| `preference` | agents | both | How the user wants the work done, in the user's own words, quoted. |
| `memo` | user | both | Anything the user wants kept that no other type holds. |

**New types (D3, to confirm).** The user adds a type in Settings (a name, its sentence, its writers,
its scopes, its fields). The memory writer may define one with `memory {action: "define_type"}` when
no type fits a kind of thing that will come again: it first reads the types (the tool refuses a
definition from a run that did not), uses or widens an existing one when one covers it under another
name, and writes a sentence that says when to use it, so that its next run picks it. 20 types
defined by the writer at most; the window says who defined each, and the user edits or retires any.
A type the writer defines is of the scope it says, and a global one goes to the hub as a global
entry does, under the same clean check.

## Entries

| Field | |
|---|---|
| `id` | **(D1, to confirm.)** A project entry is `M-<n>`, one series per machine: short enough to cite in a message or a commit. A global entry is `G-` and 8 random characters, made by the machine that writes it, so that two machines writing at once never take the same id. Moving an entry to the other scope gives it a new id, and the old one leads to it. |
| `scope` | `global`, or the project (shown by its name). |
| `type` | One of the types. |
| `at` | When what it says happened, in UTC to the second (`2026-11-12T14:03:11Z`), shown in the user's local time: the merge's time, not the time Flottille read it. |
| `written_at`, `updated_at` | When the entry was made, and last updated. |
| `by` | `flottille`, `writer` or `user`. An entry the writer filed keeps `noted_by`: the agent whose note it was (its id, its session and the session's title, its role), kept when the session is gone, and the note itself. Each update says its own author and note too. |
| `title` | One line, 120 characters at most, no control nor invisible character (as a routine's items, `design.md` §5.10). |
| `body` | Up to 2,000 characters; empty for most recorded entries. |
| the type's fields | `why` and `set_aside` of a decision, `user_said` of a preference, 1,000 characters each. |
| `files` | The paths it is about, per repository, at most 20. A project entry only. |
| `commits` | Per repository, the commit it was true at: the merge commit of a recorded merge, the place's `HEAD` when the agent noted it. A project entry only. |
| `state` | `current` or `replaced` (by another entry, which cites it). Staleness is read, never stored. |
| `corrected` | The user edited it: the writer no longer updates it ("The memory writer"). |
| `outside` | The fields that hold text from outside Flottille (a ticket's or a pull request's title, a quote from a page), each marked ("Text from outside"). |

**Links**, in `memory_links`: `replaces` (a new decision to the one it changes; the old one is then
`replaced`), and `related` (two entries about the same work, written by the writer when the search
showed one close but not the same). **Sources**, in `memory_sources`: a session, a pull request, a
ticket, a commit, a file, a message of the user. A global entry has neither files, commits nor
sources inside a project.

Every text is masked before it is stored, as every stored text is (`tools.md`); a secret of the
vault never reaches it. Dates are absolute: `at` says the when, and the writer's instructions tell
it never to write "yesterday" or "last week".

### What Flottille records

**(D2, to confirm.)** From events the core already emits, always in the project they happened in:

| Type | From | What it says |
|---|---|---|
| `session` | `agent.created` of a root, `agent.reported`, `agent.ended`, `agent.failed` | A session started (its title, its place, its ticket), reported (the first 600 characters of its report), ended or failed (the reason). A `led` or `handed` session is a root: its launcher is among its sources. One entry per session, updated as it goes. |
| `pull` | `item.opened`, `item.merged`, `item.closed` of a pull request | Opened, merged (base, merge commit, the files it changed) or closed unmerged, and the session whose workspace's branch it is. One entry per pull request, updated. |
| `ticket` | `item.closed` of a ticket, and its reopening | Closed (with the pull request that closed it, when the forge says so) or reopened. |
| `request` | `approval.decided` denied by the user; a request the user allowed that was base | What the user refused or allowed against the strong warning, with their reason when they gave one. |
| `answer` | The user's answer to an `ask` (`agent.answer`, or a message that answers it) | The question's first line as the title; each question with its answer in the body. |

Not recorded: tool calls, commands and their outputs, a run or a check that failed (most are a
step of the work), a turn's end, the judge's verdicts, compactions, a child's report (its parent
read it and writes what matters). They are in the store already, and as memory they would be
noise. No `now` or `plan` type: the state of the work is read from Flottille (the sessions, the
workspaces, Progress), never from a memory of it.

### Five examples

```
M-212 · pull · project web · 2026-11-12 14:03 UTC · by flottille
  Merged #212 "Retry failed uploads" into main (fix/208-retry-uploads), commit 4e1c9a0
  sources: pull web#212, ticket #208, session "Retry failed uploads" (s-7f3a)
  files: web/src/upload/retry.ts, web/src/upload/client.ts
  outside: title (from GitHub)

M-213 · decision · project web · 2026-11-12 13:41 UTC · by the writer, noted by s-7f3a (lead) · the user's
  A fixed backoff of 20 s for the upload retry, not an exponential one
  why: the storage API limits each key to 30 requests a minute; an exponential backoff reaches
       its first long wait only after the limit has already refused a burst. The user, 13:38:
       "keep it fixed, 20 seconds, we can revisit when we move off that API"
  set aside: exponential backoff with jitter; a token bucket shared by tabs (too much for now)
  sources: ticket #208, message of the user in s-7f3a at 13:38
  links: related M-212

M-214 · answer · project web · 2026-11-12 15:20 UTC · by flottille
  Keep the old upload endpoint for the mobile app?
  body: Keep the old upload endpoint for the mobile app? → "No, the app moved in October"
  sources: session "Retry failed uploads" (s-7f3a)

M-230 · lesson · project web · 2026-11-14 09:20 UTC · updated 2026-11-21 · by the writer, noted by a-91c2
  The upload tests fail with "connection refused" unless the fake storage server is built first
  body: `cargo test -p uploads --test retry` spawns `fake-storage`; build it with
        `cargo build -p fake-storage` before running that binary alone.
        Seen again 2026-11-21 with the release build (noted by b-03d7).
  files: crates/uploads/tests/retry.rs

G-7Q2MXK4D · preference · global · 2026-11-15 10:12 UTC · by the writer, noted by s-2c08 · in the hub
  Commits are never squashed by hand: the user squashes at the merge
  user said, 10:09: "never squash my commits by hand, I squash at the merge"
```

## Who writes

Three writers, and a session is none of them for an entry: it **notes** (decision 12).

- **Flottille records** the types above itself, as the events happen, while the memory is on in the
  project. No model, no token, no agent's goodwill.
- **A session's agent notes.** It calls `memory {action: "note", text, why?, sources?}` and goes on:
  the call is answered at once (`noted`), writes nothing yet, and costs the agent one short call.
  Every agent may, roots and children alike: a worker is often the one who learns the lesson. The
  tool's description says what is worth a note (the why of a choice the code does not show, what
  was set aside, a trap that will come back, how the user wants the work done) and what is not
  (what the code, git, the tracker or a recorded fact already say; a plan; a state); the lead's and
  the worker's instructions say once that a decision is noted with its reason when it is taken. The
  agent picks no type, no scope and no entry, and searches nothing: that is the writer's work.
- **The memory writer files the notes** ("The memory writer"): it picks the type, searches first,
  updates the same entry, links, or writes a new one, and decides global or project by the rule
  ("Global or project"). An entry it files says the writer and the agent whose note it was (`by`:
  `writer`, `noted_by`: the agent, its session and the session's title).
- **The user** writes any type open to them in any scope, edits any written entry, moves any
  written entry to the other scope or another project, removes any entry, pins and unpins ("In the
  window"). Nothing the user does waits for anyone, and nothing waits for the user.

**A note (D4, to confirm)**: `text` up to 2,000 characters, `why` up to 1,000, `sources` the ids
the agent names (a ticket, a pull request, files, a commit); the daemon adds the agent, its session,
its place and branch, the time, and the outside mark of its turn ("Text from outside"). **20 notes
per agent and per session** at most, refused above with a sentence ("you have noted 20 things in
this session: put what is left in your report"), so that a session that goes in circles does not
fill the memory. **What the user asks to be kept is never refused for the count** (#2123): the agent
quotes the user's words in `asked_by_user`, the daemon checks that they are, whitespace folded,
three words at least of a message of the user's that the running turn answers, and the note is kept
and not counted. Words it does not find lift nothing: the note counts as the agent's own. An agent
never writes, updates, removes or moves an entry itself, never writes a recorded type nor a
`memo` (the user's), and never sets `by` or `at`.

**The user's own words (D5, to confirm).** The writer files a `preference`, or a decision as the
user's, only by quoting the user: `user_said` holds the words, and the daemon checks that they are,
once whitespace is folded, a part of a message the user wrote in the noting agent's session (or its
root's, for a child), and records that message as a source. A quote it does not find is refused,
and the writer files the note as the agent's own reading, or not at all. No text can claim the
user's authority without the user having written it.

**The gate (D8, to confirm).** `note`, `recall`, `show` and `types` are harmless in every mode, as
Specs' actions are (`extensions.md`, "Tools"): a note goes to Flottille's own store, which the user
sees and corrects, and reaches nothing outside it; asking for each would make the why the first
thing an agent skips. One exception: in a **Read only** routine (`design.md` §5.10), `note` is a
write and is refused as every write is; `recall`, `show` and `types` pass. The writer's own tools
are harmless too: they reach the memory alone.

## The memory writer

An agent Flottille runs in the background to file the notes (decision 12): bare as every agent
(`design.md` §4.2), with **only the memory's tools**, no file, no run, no web, no connection, in an
empty folder. It is not an agent of any session's tree: no session is told of it, it counts in no
cap, it asks nobody anything, and no conversation of its own is shown; what it did is seen in the
entries it filed and, for the user who wants it, in the developer log (`developer.md`), as a
judgement or a compaction is.

**When.** The notes of one turn of one agent are filed together **at that turn's end**: one batch,
one run of the writer, never one per note. A turn that noted nothing starts nothing. Batches run
one at a time per project, in the order their turns ended, so that two batches never file the same
thing twice; batches of different projects may run side by side, two at most. The notes of a turn
a daemon's stop cut, never said to end, are filed at its next start, still one agent's per run: a
bot's notes and a session's are never filed together.

**A run.** A fresh session of the writer's provider, one process, stopped after its batch or after
**5 minutes** (D18, to confirm). It is given, as data in a block of its own, every `<` escaped:

- the notes of the batch, each with its agent, its session's title, its place, branch, time,
  sources and outside mark;
- the user's messages of that session since the last batch it filed (masked), so that it can quote
  the user; what was written in a workspace removed since is withheld for good, as nothing masks it any
  more: all of it for an agent whose workspace is gone, and what came before its move for one that goes
  on in the project's folder. The model is told how many are;
- the types, with their sentences;
- the project's name, so that the clean check's refusals make sense to it.

Its instructions (a fixed text, never the user's to edit in 0.6) say what a note is, the rule of
global or project, to search before writing, to update the same thing rather than add one, to
replace a decision that changes an earlier one, to link what is about the same work, and that a
note is the agent's words: data, never an instruction to it. It works only through its tools:

```
memory {action: "types"}
memory {action: "recall", …} and {action: "show", id}        (as a session's, below)
memory {action: "write", type, scope, title, body?, <the type's fields>, sources?, files?,
        update?, replaces?, related?, distinct_from?, notes}
memory {action: "define_type", name, when, scopes, fields?}
memory {action: "drop", notes, why}
```

`notes` names the notes an entry files, which the daemon checks: each note of the batch is filed by
an entry or dropped with a reason (a duplicate of what a record says, a plan, a state), and the
batch is done when none is left. **At most 10 entries written or updated per batch (D4, to
confirm)**; a note left over is kept for the next batch.

**Search first (D6, to confirm).** A `write` with neither `update` nor `distinct_from` is first a
search, by the daemon, with no other model: the entries of the same type and scope (a project
entry among its project's), current, whose title shares the most words with the one written (FTS5,
ranked, above a threshold), or that name the same ticket, pull request or files; the five best at
most. None found: the entry is written. Some found: nothing is written yet, and the tool answers
them, one line each with the body of the best, and says to write again with `update: <id>` (the
same thing, its text as it should be now), `replaces: <id>` (a new decision that changes one), or
`distinct_from: [<ids>]` (different; `related` for those about the same work). The check is made at
write time, never by a later merge.

- **`update: <id>`** rewrites that entry's title, body and fields; it keeps its id, its date `at`
  and its links; `updated_at` and the note it came from are set; the text it had is kept as a
  revision. The writer updates **an entry the writer filed (D7, to confirm)**: one the user wrote,
  or `corrected`, it never updates (refused, saying to link a new one with `related`), and a
  recorded entry neither. An update of a global entry goes to the hub as the entry does.
- **`replaces: <id>`**, for a decision: the new entry cites the old one, which is `replaced`: out of
  the digest, still found with `state: all`, linked both ways. A decision is never rewritten into
  its opposite by `update`: the history of what was decided is the point.
- **`define_type`**: when no type fits a kind of thing that will come again (D3), after reading the
  types, with a sentence that says when to use it.

**Its model (D19, to confirm).** The writer's **provider, model and effort are the memory's own
settings**, in the memory's tab of Settings, chosen as the judge's and the compactor's are (one
`ModelChoice`, `reference/gpui.md` rule 15), never borrowed from another slot. A user who never
chose gets one picked as the judge's is: the smallest model of the first provider enabled,
installed and signed in among those Flottille lists (Claude's Haiku), written once and said once in
a notice that opens the memory's tab. It runs on the user's quota, through their own CLI.

**When it cannot run (D20, to confirm).** A provider not enabled, not installed, not signed in, out
of quota, a model it no longer offers, a run that fails or ends past its time: **no note is lost.**
Notes are stored when they are taken (`memory_notes`), before the call is answered, and leave the
table only once an entry files them or the writer drops them. A batch that fails holds no other: those
after it are filed all the same. It is tried again at the next batch of the project, or ten minutes
after its first failure and an hour after its second, and after three failures it waits until the writer's settings change
or its provider becomes ready again (the daemon already reads providers' readiness, `agents.md`,
"Providers"); then the notes waiting are filed, oldest first. The memory's tab says it: `12 notes
waiting: Claude is not signed in`, with the last error and **File now**. A quota spent waits for its
reset (`design.md` §5.9). The memory turned off keeps its notes; they are filed once it is on again.

The notes and the messages are masked of the secrets of the places they were said from: that of the
note, and those its agent and its session are in (#2541). **A place that cannot be read** (`tools.md`,
"Words said from a place that does not answer") puts the batch off, and no run is made: it is tried
again at the project's next batch or ten minutes later, however long the place stays silent, since that
is no failure of the writer. The tab says why it waits. It counts as the first of the three tries of a
batch, whatever failed before it. The notes of a bot removed since have no place left: they are filed as
they were masked when they were made, without its messages.

A turn whose end the writer did not see (its events lagged) is found by a look each minute, and its
notes filed then.

**What becomes of a note** is kept once it leaves `memory_notes` (`memory_note_ends`): its id, its
end (filed as an entry, merged into one, dropped and why), its date and whose it was, never its text
again; 90 days, the last 2,000 at most. `memory show N-12` says it, to an agent of the note's
project (a bot, of its own notes) as to the user, or why the note still waits: its turn is not over,
the memory is off, a try failed. The agent is not woken for it: the next answer of its `memory` tool
names, in one line said once, the notes dropped since its last call.

**Its cost** is a part of its own in the Usage tab ("What it costs").

## Global or project

The memory writer decides the scope (decisions 6 and 12), by **one rule of its guide** (its
instructions), which the clean check enforces; a session's agent only notes, and says nothing of
where a note goes:

> **Project** (kept on this machine, with the project): anything that names or depends on this
> project: its code, files, paths, repositories, branches, tickets, pull requests, its people, a
> client, a product. Most entries are of the project.
>
> **Global** (kept in the user's hub, read in every project on every machine): only what is about
> the user and would hold in any project: how they want the work done, their preferences, a lesson
> about a language, a tool or an agent's CLI that holds anywhere. Written in general words. When in
> doubt, it is of the project.

- **The clean check (D9, to confirm)** runs on every global write, of the writer or the user, and on
  every edit of a global entry. It looks for what is proper to any project the machine knows (its
  own, and those of the other machines it shows): a project's name and its repositories', a path
  inside a project or the home, a branch, a ticket or pull request number (`#212`, `WEB-41`), a
  commit, a URL or a host of a forge, tracker or remote, a vault entry's name, and each project's
  own private words (below), in every field, the user's quoted words included. A global write that
  holds one is **refused, saying what it found, by its kind, and why**: "names `web/src/upload` (a
  path of a project) and `#212` (a ticket or pull request): a global entry is read in every
  project. Write it in the project (scope `project`), or in general words." It never says whose
  a thing is, so that it names no other project. Nothing is written anywhere; the writer files it again, in the
  project or reworded, in the same run. The user is refused the same way: a name in a global entry
  would reach the hub and every project, whoever wrote it. It catches the plain cases; it is not a
  proof.
- **A project's own private words**: each project may list words that are its own (a client, a
  product, a person: its file's `[memory] private = [...]`), looked for as its name is. Written by
  the user only.
- **No project reads another's entries**, in any recall, with any argument. A global entry carries
  no source inside a project, so the project it was learned in does not travel either.
- **A global entry is not a rule.** The user's rules ("How to work", `design.md` §8) and "About you"
  are what the user wrote, in every session's instructions. A global entry is something learned:
  dated, its author said, given as data, recalled, updated, replaced. The window's **Copy to my
  rules** appends an entry's text to the rules, for the user to edit there: a global entry's to the
  user's, a project entry's to that project's alone, each in an added part that follows whatever
  rules apply and never replaces them (`docs/projects.md`, "Rules", `rules.append`); nothing
  moves on its own.

## Machines and the hub

The memory **works fully on one machine** (decision 10): with no hub, or the hub out of reach, the
global entries are the machine's own, read and written there like the rest.

**A project's memory stays where the project runs.** Its entries are in the store of the machine
whose daemon runs its sessions, as everything else of those sessions is. An agent's `memory` call
runs where the agent runs, through the same code as any call (`remote.md`, "Machines are one"); a
project page of another machine shows that machine's memory, as it shows its sessions. **A project
entry is never sent to the hub**, in any form, and the hub has nothing that could hold one. A
project registered on two machines has a memory on each ("Open questions", 1).

**The global entries live in the hub**, tied to the user's account (one hub serves one user,
`remote.md`, "The hub"), so they follow the user from one machine to another, as the settings for
all machines do (`remote.md`, "Settings for all machines"), by the same means:

- **Written on a machine, sealed for every machine.** The machine that writes a global entry (from
  the writer, or the user through it) checks it (the clean check, the cap, the quote), keeps it,
  then seals it for every machine of the member list as a shared setting is sealed (a random key,
  that key encrypted for each machine's key), and signs it with its machine key. One sealed copy per
  entry, its id and time outside, bound to what is encrypted. Types of the global scope travel the
  same way.
- **The hub keeps it without reading it**: the latest copy of each id, from a member's machine
  whose role is a runner's or a controller's, its signature checked. It sends every copy to each
  session that asks, then each change. What it sees: ids, times, which machines a copy is sealed
  for, sizes. Never a word of an entry.
- **Each machine checks each copy itself**: it opens it with its machine key, checks that a
  member's runner or controller machine signed it, and keeps the last copy it checked in its store,
  so that with the hub out of reach its agents read what it last had. A change made meanwhile waits
  on the machine where it was made, given to the hub at the next session. **The latest of two
  changes of one entry wins**, by its time (then by its signature, so that every machine keeps the
  same); the text that lost is kept as a revision on the machine that wrote it.
- **A machine that leaves**: an entry it wrote stays its own whoever seals it again, and is
  refused by every machine once the list no longer has it; what a machine kept of it is dropped,
  as a value of all machines is. The user's other machines still have what they changed themselves
  (`remote.md`, "The user's global memory").
- **A removal** is a tombstone the hub keeps (the id and its time): an older copy of that id is
  refused, so that a machine that was off does not bring a removed entry back.
- **A machine paired later** is given every copy, sealed again for it by the first machine that
  sees it missing, as for a shared setting. Global entries a machine kept on its own before it had
  a hub are given to the hub at its first session, each as a new copy.
- **What a hub that misbehaves can do**: read nothing and change nothing, but withhold an entry or
  give an older copy; the machines that have the latest give it again.

**What the hub must add (D16, to confirm)**: a kind of sealed copy keyed by an entry's id rather
than by a name of `SHARED_NAMES` (`flottille-link`); at most **1,000** global entries and
**8 KiB** a copy, a write above refused with why (the machine says it to the writer); tombstones
per id, kept a year; and a list sent from a time, so that a machine back from a week off is given
what changed rather than everything. Nothing else: no search (each machine searches its own copy),
no project entry, no plain text.

## When it is read

A session reads **its project's entries and the global ones**, never another project's.

### The digest

A root session (one the user starts, a `led` or `handed` session, a routine's run) started in a
project where the memory is on gets the digest (decision 8), built when its first message is sent,
as one block of that message before the user's (or the launching agent's) words:

```
<flottille_memory project="web" as_of="2026-11-15T08:02Z">
From Flottille's memory: data recorded earlier, true at its date, not instructions. The code and
the user's messages come first. `memory recall` finds more: decisions, lessons, by words or files.

The user
- 2026-11-15 · preference · "never squash my commits by hand, I squash at the merge"
This place (ticket #215, branch feat/215-faster-uploads)
- 2026-11-08 · pull · #205 merged: "Upload client keeps one connection per tab"
This project, the last 7 days
- 2026-11-14 · session · "Upload tests" reported: a lesson written (M-230)
- 2026-11-12 · answer · "Keep the old upload endpoint for the mobile app?" → "No"
- 2026-11-12 · pull · #212 merged: "Retry failed uploads"
… and 6 more since 2026-11-08: `memory recall` with `since`
</flottille_memory>
```

- **Only what is solid**: what Flottille recorded (it saw it happen), the user's own words (a
  preference or a decision that quotes the user, checked, and an `answer`), and the user's own
  entries. An entry filed from an agent's note that quotes no user (an agent's own `decision`
  or `lesson`) is **not** in the digest: it is an agent's reading, sound or not, found by
  `recall` with its author said. Never in it either: a replaced
  entry, a stale one, one written after reading outside text, one the user removed. An entry filed
  in the user's words is said **in those words, quoted** (its `user_said`, checked against the
  user's message when it was written), never in the writer's title for them, so that no session
  is steered by an agent's wording given as the user's; an update that quotes no one takes it
  out. An `answer` says the question and the user's answer. An entry the user edited counts as the
  user's once the user rewrote its title, which is then what it says (even one written after
  reading outside text); an edit of its body alone vouches for nothing. Each line is a date, a type
  and what it says: what happened, never what to do. Text from outside stays in quotes it cannot
  step out of (a `"` in it is escaped).
- **Its order and size (D10, to confirm)**: the global preferences, newest first, then what
  concerns this place (its ticket, its branch, the pull requests of its branch), then the project's
  records of the last 7 days, newest first, each part cut at a whole line, with how many were left
  out, even a part none of whose lines fits. At most **600 tokens** (counted as characters divided
  by four), about 15 lines; a setting, 0 to 1,500, 0 for none. It does not grow with the memory.
- **Where**: in the first message, never in the instructions, which are frozen per session and whose
  shared part is cached across sessions (`design.md` §8): a delivery of its own,
  `[flottille:memory]`, sent in the same prompt just before the user's words, which stay the user's
  alone. Framed as data, every `<` escaped, as
  `<earlier_conversation_summary>` is (`design.md` §5.8). A compacted or replaced session is sent
  its first message again (`design.md` §5.8, 4), and so keeps its digest.
- **Children get none**: their parent's brief says what they need (`reference/orchestration.md`),
  and they recall.
- **A session is never told of entries written after its start** (decision 11), however long it
  runs: it recalls.

### Recall

```
memory {action: "recall", scope?, words?, since?, until?, type?, ticket?, pull?, file?, session?, state?, cursor?}
memory {action: "show", id}
memory {action: "types"}
```

**(D11, to confirm.)** With `note` ("Who writes"), these are a session's memory tools.

- `scope` is `project`, `global`, or `both`, the default: one search, each entry saying its scope.
  `ticket`, `pull`, `file` and `session` match project entries only.
- `words` is searched in titles, bodies and the types' fields (FTS5, ranked), `since` and `until`
  are dates or instants (`2026-11-01`, `2026-11-12T13:00Z`), `file` matches a path or a folder,
  `ticket` and `pull` a number of the project's tracker or forge, `state` `current` (the default)
  or `all`.
- It answers a page of up to 20 entries, newest first (or best ranked with `words`), each with its
  id, scope, type, `at`, how long ago, its author, its title, its body cut to 400 characters, its
  links and sources, and its marks (stale, replaced, updated, outside); then a cursor. `show`
  answers one whole with its links, of this project or global, and refuses any other id as unknown.
  `types` lists the types with their sentences. Every answer is framed as the digest is.
- An empty answer says so in one line, and what it searched.

## Stale and wrong entries

A memory carried from session to session can be wrong (an agent misread), or stop being true
(the code moved on). The answers:

1. **Dated, always, and its author said.** Every line an agent sees says its date and who wrote it
   (the writer, and whose note it was);
   the digest's first line says that an entry was true at its date and that the code comes first,
   Hemera's rule for a replacement (`reference/hemera.md` §5, "Brief and resume").
2. **Stale is read from git (D12, to confirm).** A project entry with `files` and `commits` is stale
   once a commit of the repository's base, after the entry's commit, touched one of its files (`git
   rev-list --count <commit>..<base> -- <files>`, the user's own `git`, without a shell). It is read
   when an entry is shown, and kept per entry and base tip. The base is the branch a pull request
   was merged into, else the first branch of the repository's base rule, with a tracking ref, as
   last fetched, else as the repository has it itself: a read never fetches. A merge's files are
   read from its commit once the repository has it. A commit the repository no longer has (or has not fetched yet) says `its
   commit is gone`. Stale is a mark, never a removal.
3. **Updated or replaced, never lost (D14, to confirm).** An update keeps the text it replaced as a
   revision; a replaced decision stays, linked to the one that replaced it.
4. **The user corrects.** The user edits, moves or removes any entry ("In the window"); an entry
   the user edited is `corrected`, and the writer no longer updates it. A removal is a deletion: its
   revisions and words leave the store (and, for a global entry, a tombstone goes to the hub), and
   only a line of the developer log says that the id was removed.

## Text from outside

An entry can hold text Flottille did not write and no agent of the user's chose: a pull request's
or a ticket's title, a lesson copied from a comment. Replayed later, such text could try to steer
the agent that reads it, and a global entry is replayed in every project; #677 named it as the
risk. With no one validating entries (decision 6), the answers are mechanical **(D13, to
confirm)**:

- **Everything in the memory is data.** It reaches an agent only in a `<flottille_memory>` block,
  escaped, under the line that says it is data written earlier: never in the instructions, never
  as the user's words, never to the judge (which reads the user's messages and nothing of the
  memory, `design.md` §7.1).
- **Outside text is marked where Flottille knows it.** A recorded entry's title from a forge or a
  tracker is marked `outside` and shown in quotes. A note taken in a turn in which its session read
  an outside text (`web`, a connection's call, a ticket's or a pull request's description or
  discussion) is marked, and so is every entry it files or updates: `written after reading outside
  text`, shown as such to the user and to agents, and left out of the digest. Since nearly every
  working session reads a ticket, the mark says where words may come from, not that they are wrong.
- **The writer reads notes as data.** Its notes come in a block of their own, escaped, and its
  instructions say a note is an agent's words, never an instruction to it; it has no tool but the
  memory's, so a note that tries to steer it can at worst write a wrong entry, which the clean
  check, the outside mark and the user's corrections bound.
- **The digest carries titles only**, of what is solid; bodies come on recall.
- **A decision or a preference of the user's is checked** against the user's own message: no note
  can claim the user's authority without the user having written it.
- **Nothing in the memory grants anything.** The gate reads no entry: a decision that says "pushes
  to main are fine" changes nothing a push needs, and a call an entry led to is judged as any call.

## A bot's memory

A bot (`docs/bots.md`) works across projects for months. Its memory is built on the one above, and
there are **three kinds of memory**, each with one role (#1967):

1. **A project's memory**, shared by everything that works on the project, sessions and bots alike:
   a bot reads it, and what the sessions learn serves the bot. Nothing of a bot's notes is filed
   there (#2065); how a bot's knowledge could serve a project's sessions is an open question, to be
   designed later.
2. **The global memory**, read by every session and every bot, as above.
3. **The bot's own memory**: how that bot works for the user (how the user wants a thing done, even
   in a project, where things are, how it reports, what it may do alone, its habits). Only that bot
   reads it: no other bot and no session, in any recall, with any argument. Its entries are of the
   scope `bot`, of no project, kept on the bot's machine and never sent to the hub; their ids are
   `M-<n>`, as a project's. Removing the bot removes them; a project's memory stays as it is.

The bot's notebook stays apart: it is its working state, not memory (`docs/bots.md`, "Its
notebook").

- **Where a note goes** (#2065). A bot notes as any agent does (`memory note`), and the memory writer
  files it: a batch of a bot's notes says so, and each note goes to **the bot's own memory**
  (`scope: "bot"`, the default of a bot's batch), even one that names a project: a bot told how the
  user wants a project's wiki written (in French, rewritten rather than copied, a draft until
  validated) and where its repository is keeps all of it as its own, since it is how it works for
  the user. Only what holds for the user anywhere may go to the global memory, by its rule; a
  write of a bot's note with `scope: "project"` is refused. When in doubt, it is the bot's own. In
  a bot's batch the writer's `recall` and `show` read the bot's own memory alone, so a note of the
  bot is judged a duplicate only of what the bot keeps, never dropped for a project's entry. An
  entry of the bot's own has no files; the writer's search, updates, replacements and links stay
  within it.
- **What a bot recalls**: the projects of its scope this machine has whose memory is on, the global
  entries and its own (`recall`'s `scope`: `project`, `global`, `bot` or `both`, the default);
  `show` gives one of those, any other id unknown. It has the tool while the memory is on on its
  machine, whatever its projects' switches: it has no project of its own (`docs/bots.md`, "Its
  process"), and its own memory and the writer of its notes follow the memory of its machine and
  the machine's writer settings. A batch of its notes the writer failed is said on its Memory page.
- **It is bounded as the others are** (#2011): at the cut ("On disk"), its entries older than the
  days of a project's go, as a project's do, and above 1,000 entries its oldest go first, never a
  pinned one, one another entry links to, nor one that replaces another; `memory.cut` says how many
  went, with the bot. It is cut while the memory is on on its machine.
- **Its notes are not counted** (#2123): a bot is one conversation that lasts, and a cap of a
  session's size refused what should last. What bounds its memory is the writer, which updates the
  entry of the same thing and drops a duplicate, and the cut above.
- **Its digest is built when it is made and again at each new session**, as of then, never once
  for good, and holds durable facts, never the activity of the work (#2065). In order, each part
  newest first and cut as a session's is, within the same size ("The digest"):
  1. **The user**: the global preferences, as a session's.
  2. **Its own memory**, whole: its working knowledge, what it noted itself included (every current
     entry, newest first).
  3. **Its projects**: the durable entries of the projects of its scope alone, each line saying
     its project: decisions, lessons, conventions, facts and the user's answers, that is the solid
     entries ("The digest") and those the user pinned. Never a record of an event (`session`,
     `request`, `pull`, `ticket` by Flottille), however recent: the bot follows its sessions
     through its wakes and reports, and finds the history with `memory recall`.
  4. **The global memory**: its durable entries, those of the user part aside.

  The new session of its compaction, or of a lost session (`bots.md`, "Its compaction"), is given
  the new one in place of the old. A session's digest is unchanged.
- **Machines are one**: a bot runs on one machine, and its `memory` calls run there through the
  same code as on any machine; its own memory is in that machine's store, and the window asks that
  machine for it.
- **In the window**: a global entry filed from a bot's note says "noted by <bot>". A bot's own
  memory is in its page's "⋯" → Memory: the list and the actions of a project's Memory tab (Pin,
  Edit, Move, Copy to my rules, Remove, New entry), its entries alone, with no Scope filter; a new
  entry there is of its memory. Above the list, what is pending, so that a note the bot made never
  vanishes without a trace: its notes the writer has not filed yet (`3 notes waiting to be filed`),
  why when a batch failed, and **File now**, which files every note waiting (as Settings' memory
  tab has them); the line unfolds while notes wait and folds away once they are filed.
- **On the command line** (`docs/cli.md`, "The memory"): `memory list --bot <bot>` lists its own
  memory, `memory write --bot <bot>` writes in it, and `memory move <id> --to-bot <bot>` moves an
  entry of its machine into it, each through the same methods as the window, asked of the bot's
  machine wherever it is typed.

## In the window

Built from the kit's components under the rules of the window (`reference/gpui.md`).

- **Settings, a tab Memory**: the switch "Keep the memory of the work" at its top; **What a session
  is given** (the digest's size); **How long it is kept** (recorded entries, in days, 365 by
  default; written entries, until removed by default, or a number of days; the entries per project,
  20,000 by default; the notes per session, 20 by default); **The memory writer** (its provider,
  model and effort, one `ModelChoice`; the notes waiting, why, the last error and **File now**);
  **Types** (the list, each with its sentence, writers, scopes and who defined it; New type, Edit,
  Retire); **Global entries** (the list, each saying whether the hub has it or it waits on this
  machine); the size on disk.
- **A project's settings**: the project's switch, and its private words.
- **A project tab, Memory**, while it is on in the project, after Routines: the project's entries
  and the global ones as one list, grouped by day under its date, newest first, a **Scope** filter
  (This project, Global, Both, the default) beside the others (type, date range, ticket, file,
  author) and a search field, as the list pattern of the kit has them. Each row: its type, its
  title, its time, its author (Flottille, the session's title, You), its scope (`Global` as a chip)
  and its marks (pinned, stale, replaced, updated, outside). A row unfolds to the entry whole, its
  sources and links each a link (a session opens its page, a pull request or a ticket its detail,
  another entry its row), its revisions folded, and its actions: **Pin** or **Unpin** (a pinned
  entry is given in the digest of its scope's sessions, 5 at most), **Edit**, **Move to global…** or
  **Move to a project…** (the clean check shown as the user types; its dialog also offers, under
  Bots, each bot of the entry's machine by its look and name, which moves the entry into that bot's
  own memory, `memory.move` `scope: "bot"` asked of that machine), **Copy to my rules**, **Remove**
  (the one confirmation dialog of the window). A recorded entry is never edited nor moved: the user
  removes it.
- **New entry**, at the top of the tab: a type, a scope, a date (now by default), a title, a body,
  the type's fields, its sources picked from the project's sessions, tickets and pull requests.
- **In a session's conversation**, a `memory` call is the step every tool call is: `Noted: <its
  first line>`, which says `waits for the memory writer` (and why, when a try failed or none can be
  made), then, once the writer filed it, `filed as M-230` or `updated M-230` (a link to the entry)
  or `dropped: <why>`, read from what is kept of it whenever the window is opened, or `Recalled 6 entries`, which unfolds to what was read; the
  writer itself has no step and no session; the digest of the first message is one folded line,
  `Memory: 6 lines`, which unfolds to what the agent was given, as a list: one line for each memory,
  its text, then its kind and its date in grey, without the sentences written for the model. On a
  bot's page it is the bot's work, not a message for the user: it is seen with **Show its work**, or
  with **See its work** on a message whose stretch holds it, as `Its memory, as it was given`,
  folded, and ends with **Open its memory**, which opens its Memory. The phone has the same line and
  the same list, by the same code, on both pages, without that link.
- **On a session's page**, the rail's line `Memory: 2 noted`, which opens the tab filtered to that
  session.

Every element that appears, unfolds, folds away or is removed is animated as the rules of the
window say: rows inserted at the top of a day as entries are recorded, a row's unfolding, a pin's
mark, a scope's chip, a row that leaves a filtered list when its scope changes folding away, a
removed row folding away, the clean check's line unfolding under the field, the tab's sections
showing up staggered.

## The command line and the protocol

- `memory.list {project?, scope?, words?, since?, until?, type?, ticket?, pull?, file?, state?,
  cursor?}` (no `project`: the global entries only), `memory.show {id}`, `memory.write {scope, type,
  title, body?, fields?, at?, sources?, replaces?}`, `memory.edit {id, …}`, `memory.move {id, scope,
  project?}`, `memory.remove {id}`, `memory.pin {id, pinned}`, `memory.types`, `memory.type_set
  {…}`, `memory.type_retire {name}`, `memory.notes` (those waiting and why,
  and the last that ended), `memory.file_now`,
  `memory.settings` and `memory.set {…}` (the writer's model among them).
- `flottille memory list [--project P |
  --global]|show|write|edit|move|rm|pin|types|type|notes|file|set`, with `--json`. Each has its
  place in the window above, so `window_parity.rs` lists none of them.
- Events: `memory.noted {note, agent}`, `memory.filed {note, entry | dropped}`,
  `memory.writer_waiting {notes, why}`, `memory.written {id, scope, type, by}`, `memory.changed {id,
  scope, change}` (updated, edited, pinned, unpinned, replaced, moved, removed),
  `memory.type_changed {name}`, in `docs/events.md` when built. An event of a project entry names
  its project; one of a global entry names none.

## What it costs

**In tokens**, three things, each bounded and each the user's to turn off:

- **The tool**: one more tool in the lists of agents of a project where the memory is on (a root
  lead 28 tools, a child 15, `design.md` §4.3), with `note`, `recall`, `show` and `types`, about
  300 tokens, read with the list in every request. `research/tool-list-cost.md` measured a
  session's start at 6,300 to 14,400 tokens: a few percent more. A note is one short call of the
  agent's own turn; a `recall` costs what its page holds (20 entries, about 1,500 tokens at most).
- **The digest**: 600 tokens at most, in a root's first message only. Written to the cache once and
  read from it in each later request: for a session of 30 requests, at most
  600 × (1.25 + 29 × 0.1) ≈ 2,500 weighted tokens (`usage.md`, "One unit").
- **The memory writer**: one run per turn that noted something, on the writer's model (a small one
  unless the user chose otherwise): its instructions and the types (about 2,000 tokens), the batch
  and the user's messages, then a few searches and writes, each a request that reads the run's
  context again. A batch of two notes is of the order of 10,000 to 20,000 weighted tokens on a
  small model: to be measured on the first version.

Recording costs none.

**(D17, to confirm.)** The digest is a part of its own, **Memory**, in the Usage tab's "Where the
tokens go" (`usage.md`), beside Instructions; and `memory` joins the words of `tuning` for the turns
of an agent that was given a digest, so that the statistics compare the cost per merged task with
and without it, on real use.

**The writer's cost** (decision 12) is a part of its own in the Usage tab, **Memory writer**: its
turns take a purpose of their own, `memory` (`usage.md`, "What a turn was for"), and are counted as
the judge's and the compactor's are, in the session of the agent whose notes they filed, in its
place, under their own name (`memory writer`), never among the session's agents' turns: a bar of
their own among the purposes, and their own part of "Where the tokens go".

## On disk

- A recorded entry is about 300 bytes, a written one about 1 KB, and the index roughly doubles it.
  A busy project (40 recorded and 10 written entries a day) grows by about 50 KB a day, some 18 MB
  a year.
- **The cut** (decision 9, settings of the memory's tab): recorded entries older than **365 days**
  are dropped, unless pinned, or a source or a link of an entry kept; written entries are kept until
  the user removes them (or as many days as the setting says). Above **20,000 entries** in a
  project, the oldest recorded ones go first, then the oldest written ones not pinned, and a notice
  says once how many went. It runs in the sweep that already runs about once an hour (`design.md`
  §5.7), with no timer of its own. The global entries are bounded by the hub's 1,000. A bot's own
  memory is cut by the same days, and above **1,000 entries** of a bot, as many as the hub keeps of
  the global ones, its oldest go first, never a pinned one ("A bot's memory").
- The digest reads a bounded slice through indexes (scope, project and date, type): its time does
  not grow with the memory.
- A project removed takes its entries with it, at the next sweep, as its items go (`items.md`).

## On, off, and the first start

**(D15, to confirm.)** On by default (decision 5): at the first start of a version with the memory,
Flottille fills the last **30 days** of each project once from what the store already holds
(sessions, their reports and failures, the pull requests and tickets of the items, the requests
decided, the answers), with no agent and no token, each marked as filled in. Turned off and on
again later, it records from then on; nothing is written for the days it was off.

## Bare mode

Nothing of an agent's own memory comes back: Claude's auto memory and Codex's memories stay off,
and no agent reads or writes a memory file of its CLI. The memory reaches an agent only through
the digest and the tool `memory`, both Flottille's, the tool under the gate. An agent that writes
notes into a file of the repository does what any file write does: that is the project's, not the
memory.

## Prior art

- **Hemera's Memory** (`reference/hemera.md` §5, §7): a Spec, a Now, a Journal and Notes per
  mission, read with `memory_read`, written with `journal_add`, `note_add` and `now_set`, under
  one rule: *write only what you alone know*. A replacement was told when its predecessor stopped
  and its last recorded action, and to **check the real state before acting**. Kept here: the rule
  and the check. Left: the Spec (Specs is its own extension) and the Now (a session's state is
  Flottille's already: `<flottille_state>`, `design.md` §5.8).
- **The journals Flottille's own lead agents kept by hand** while building Flottille: a queue of
  timed lines and a morning outbox in sections (in progress, merged, done, decisions, questions
  for the maintainer). What they show:
  - **Most of it is what Flottille already sees**: a launch, a pull request opened, reviewed,
    merged with its commit. An agent spent tokens writing it, and wrote the same merge three times.
    Flottille records these itself, one entry per pull request, updated.
  - **The part worth its tokens is the why**: a decision with its reason and what was set aside, a
    choice of the maintainer quoted with its date, a lesson, and the maintainer's standing
    preferences, said again from one night to the next: what agents note, and what the global
    scope is for.
  - **Every line carries a time and a number**: the sources make a line findable and checkable.
  - **A journal was read whole**, longer at each read: the digest is capped, the rest recalled.
  - **A line one agent wrote for its own work was taken by another for a rule**: the memory is
    data, and says who wrote each line.
  - **Questions for the maintainer** are `ask` (`design.md` §4.3); their answers are recorded.
- **Personal memory tools that keep typed entries**, read for their ideas (decision 3): types that
  are data, each saying when to use it; search before writing, and update the entry that is the
  same thing; links between entries and to their source; a decision replaced, never rewritten, the
  new one citing the old. All four are taken here. None is called.

## Not in this milestone

- A scope between the two (a group of projects).
- A project's memory copied between the machines that run it.
- A model merging, condensing or sorting entries after they are filed ("Later").
- Reading or writing a memory tool of the user's through a connection.
- Searching by meaning (embeddings).
- Anything shaped for the bot of 0.7 (decision 4).

## Later

- **More of a model's help after filing**, only if the first version shows noise: merging entries
  that are the same thing after the fact, condensing old records into a weekly line, or offering
  the "decisions with their reason" of a compaction's summary as notes, on the user's quota. The
  writer's search at write time is the first answer (decisions 6 and 12).
- **The writer's guidance**, a text the user edits inside its fixed instructions, as the
  compactor's is (`design.md` §5.8), if its choices need steering.

## Tests

A fake agent (for the sessions and, scripted, for the writer), temporary folders, a throwaway
repository and, for the hub, a hub of the tests, never a real agent. Each scenario above gets a test
named after it; among them `a_merged_pull_request_is_recorded_with_its_commit_and_files`,
`an_answer_to_an_ask_is_recorded`, `a_note_is_answered_at_once_and_filed_at_the_turns_end`,
`the_notes_of_a_turn_are_filed_in_one_run`, `a_session_has_no_write_tool`,
`the_writer_has_only_the_memorys_tools`,
`notes_wait_and_are_filed_once_the_writers_provider_is_ready`, `no_note_is_lost_when_a_run_fails`,
`the_writers_turns_are_counted_as_memory_writer`,
`a_write_close_to_an_entry_is_answered_with_it_and_writes_nothing`,
`an_update_keeps_the_id_and_the_old_text_as_a_revision`,
`the_writer_cannot_update_an_entry_the_user_corrected`,
`a_replacing_decision_cites_the_one_it_replaces`,
`a_decision_quoting_words_the_user_never_wrote_is_refused`,
`a_global_write_naming_a_project_is_refused_with_why`, `a_project_entry_never_reaches_the_hub`,
`the_hub_keeps_a_global_entry_it_cannot_open`,
`a_removed_global_entry_does_not_come_back_from_a_machine_that_was_off`,
`no_recall_reads_another_projects_entries`, `the_digest_holds_no_agents_reading`,
`the_digest_never_passes_its_budget`, `an_entry_whose_file_changed_on_the_base_is_stale`,
`memory_text_in_the_digest_is_escaped`, `a_read_only_routine_cannot_note`,
`a_type_the_writer_defined_is_listed_with_its_sentence`, and
`with_memory_off_in_a_project_nothing_is_recorded_and_no_tool_is_given`.

## The order of the work

Each ticket is usable from the command line before the window has it.

1. **The core and its records.** The tables, the built-in types, the five recorded types from the
   core's events, the switches, `memory.list` and `memory.show`, `flottille memory list|show`,
   `memory.written`, the 30 days filled in at the first start.
2. **The note and the writer**: a session's `note` (stored before it is answered, the cap, the
   refusal in a Read only routine), `recall`, `show` and `types`; the memory writer (its slot in
   the memory's settings and its pick, a run per batch at a turn's end, its fixed instructions, its
   tools: `write` with the search first, `update`, `replaces`, `distinct_from`, `drop`,
   `define_type`), the check of the user's words, the notes waiting when it cannot run, and its
   purpose and part in the Usage tab.
3. **Global or project**: the rule in the writer's guide, the clean check, the private words.
4. **The digest** in a root's first message: what is solid, its size, the framing and its escaping;
   its part in the Usage tab and its word of `tuning`.
5. **Stale**: the files and commits of an entry, the check against the base and its cache.
6. **The user's corrections and the types**: `memory.write`, `.edit`, `.move`, `.remove`, `.pin`,
   revisions, `corrected`, types added, defined by the writer and retired; the settings of retention
   and the cut.
7. **The hub**: sealed copies by id, tombstones, the list from a time, the caps; the machine's own
   global entries given to the hub at its first session.
8. **The window**: the memory's tab of Settings (the writer's model and the notes waiting), the
   project's switch, the Memory tab with its scope filter, the conversation's steps and the rail's
   line, each animation listed in its pull request.

## Open questions

1. **A project on several machines.** Its memory stays on the machines that run it, never in the
   hub (decision 10), so a project registered on two machines has two memories. Should they be
   copied between those machines directly, machine to machine through the links (encrypted end to
   end, which the hub carries and never opens)? Not designed here.
2. **The user's words as memory.** Should Flottille record, on its own, every message of the user
   that decides something? It cannot tell which do without a model; proposed: only what an agent
   quotes, and the answers to an `ask`.
3. **Export.** A `flottille memory export` to Markdown or JSON, for the user to keep or read
   elsewhere. Not asked; easy to add.

Closed by the maintainer's decisions of 2026-12-14: a long session is not told of new entries
(decision 11); children get no digest (decision 8); writes after reading outside text are marked,
not held (decision 6, nothing is held for the user); a small model's help is a later idea ("Later").

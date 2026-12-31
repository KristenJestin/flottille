# Usage

Flottille records what each turn of each agent used (`reference/acp.md`, "What a turn used"). The
statistics read those rows back to answer one question: **what a finished task costs**. A change
meant to save tokens (a filtered output, an outline instead of a file) is judged by that, not by
the tokens it removes: an agent that sees less may take more turns, and most of a bill is the
prompt cache.

The statistics are those of the machine's own store: the turns its agents took.

## One unit: weighted tokens

A turn's cost is counted in **weighted tokens**:

```
input + 1.25 × cache_write + 0.1 × cache_read + 5 × output
```

The weights are the ratios of Anthropic's prices (a cache write, a cache read and an output token
against an input token); OpenAI's cached input is a tenth of its input too. They are fixed here:
they compare providers and models, and stand for a subscription's quota, without a price table to
keep up. `reasoning` is not added again: it is counted in `output` already. A count the agent did
not give is 0 in the sum, and the row is counted among the `missing` ones. The cost in US dollars
that some agents give is kept in the store as it is, and is not shown here.

## One task: a workspace

- A **task** is a workspace, named by its project and its name. Its cost is the sum of every turn
  recorded in that workspace, whatever agent took it: the root of a session, its helpers, the
  its child sessions.
- It **succeeded** when one of its pull requests was merged, as the forge reads them
  ([`forges.md`](forges.md), [`items.md`](items.md)): a pull request of the project whose head
  branch is the workspace's branch, in the state `merged`.
- It **failed** when it was removed without a merged pull request.
- Otherwise it is **in progress**, and left out of the ratio.
- A project with no forge declared on any of its repositories has no known outcome: its tasks
  show their cost and are left out of the ratio (`unknown`). So is a project that is gone.
- **Cost per merged task** = the cost of the finished tasks (merged and failed) ÷ the number
  merged. A failed task's cost counts against it: that is the point. With none merged, there is
  no ratio.
- Turns in the main checkout (`main`) are in the totals, never in a task.

## What a turn was for: `purpose`

Each turn records what it was for, from what launched its agent: set by the launch, never guessed
from a title, and the same for the agents an agent launched. One closed list, its words the same in
the store, `usage.stats`, `flottille usage` and the window:

- `session`: the user's session and the agents it launched, its child sessions included (each is
  a session of its own);
- `review`: an agent of a review, its reviewer or one of its passes, the agents Review launched
  (`extensions.md`, "Review"). The pass's title says the review's dimension (`Review: bugs`,
  `Review: security`), and each row keeps the review's reviewer, which one review's agents share;
- `judge`: the Auto judge's turn, judging a call of a session's agent (`design.md` §7);
- `compaction`: Flottille's compactor summarising an agent (`design.md` §5.8);
- `routine`: a routine's run; nothing launches one yet, the word is kept for it;
- `memory`: the memory writer filing the notes of a session's agents (`memory.md`, "The memory
  writer"), counted as the judge's turns are, under its own name (`memory writer`).

**`role` is not `purpose`.** The role is the kind of agent (`lead`, `worker`, the role a launch
named), what it is told to be; the purpose is the work it was launched for. A review's passes and
a session's helper are both `worker`s; only the purpose tells the review apart.

The judge and the compactor are a model asked one question, not an agent of the tree: their turn
is counted in the session of the agent they judged or summarised, in its place, under their own
name (`judge`, `compactor`), and is none of the session's agents' turns (a ticket's time spent
leaves it out). When the agent is one of a review's, the turn also keeps the review's reviewer: it is
part of that review's cost. A launch another machine asked for is judged here with no session of
this machine: its turn has an empty session.

## The effort

Each turn records the reasoning effort its agent ran with (`low` … `max`, the provider's own
words), or none, empty, when the agent had no such setting. The judge runs with none; the
compactor with the effort its settings give.

Rows recorded before the purpose and the effort were read as `unknown`, in both splits: never as
none, nor as a session. The window names that part **Not recorded**, and says that its turns come
from before Flottille recorded what a turn was for; a period that starts after has none.

## The account

Each turn records the account it ran on, by its name (`agents.md`, "Accounts"): its tree's with its
provider, `Default` for the first one, the judge and the compactor included. A turn of Codex or
OpenCode of before it had several (#2652, #2653) recorded none, empty, which is
read as `Default`. A name that several providers' turns have in the period is said with whose it is:
`Claude · Work`, `Codex · Work`. Rows recorded before the account was read as `unknown`. The split by account
says what each account spent, so that the user sees where a quota went.

## The bot

Each turn records the bot it was for, by its id and its name then: the bot's own turns, and those of
all it launched, its helpers, its sessions, their helpers and the sessions these started. It is found
when the turn ends, going up from the agent to what launched it until a bot. The judge's, the
compactor's and the memory writer's turns are for the bot of the session they worked for. A turn for
no bot records it empty (`No bot`).

- **On every machine alike.** What a bot launched on another machine is counted for that bot, in the
  usage of the machine where the turn ran. That machine knows it from the launch, which says that its
  caller is a bot; when the launcher is a session of there, from the ghost it holds of that session
  ([`remote.md`](remote.md), "Machines are one"), which says its bot or what launched it in turn. A
  turn that ends before that ghost came is not recorded for a bot.
- **It stays.** An agent forgotten or a bot removed changes nothing of its turns: they keep the bot
  and its name.
- **A session the user detaches is theirs**: its turns are for no bot from then on, those of before
  stay the bot's. One a bot takes for a task is the bot's while it leads it.
- **The turns recorded before** were given their bot once, at the update, by their session, while it
  was known and said what launched it. The others are read as `unknown` (`Not recorded`): those of a
  forgotten session, of one that was detached, or of one started by a bot removed since. The update
  is one statement over the turns, made as the store opens: half a second for 200,000 turns
  (measured on a CI runner, a debug build).

## The model

A turn records the model the provider answered with: the id an alias resolved to
(`claude-opus-5-5`), never the alias the session was started on (`opus`). Claude's rows recorded before
may hold an alias: a model id of one word that is a word of another one of Claude's rows
(`opus` of `claude-opus-5-5`; Claude's own ids are never one word). Another provider's rows hold
none: Codex's `o3` beside its `o3-mini` is two models. Such a row is counted under the one model of its agent's turns the alias is a
word of; with none, or several, it is kept apart under the alias, and the split by model says it
is one whose model is not known.

## The cost of a review

Beside the cost of a task, the statistics give the cost of one review on average: the weighted
tokens of a review's turns, its agents' and the judgements and compactions done for them, over the
number of reviews they were (a review is its reviewer), how many agents a review ran on average (its
own, the judge and the compactor not counted), the efforts they ran at, and its share of the cost
per merged task, so that "a review costs X % of a task" is read directly. A review's turns are in
its task's cost already: the share says how much of it. The share is a ratio of two averages, the
cost of a review over the cost per merged task, not the part of one task's cost its reviews took;
and a review run outside a workspace (of the project folder, or of a pull request) is in no task,
while its cost is in the review's.

## What was on: `tuning`

Each turn records the optimisations that were on during it, as a sorted, comma-separated list of
their names (empty when none was): `filters` while the output of commands is filtered, `outline`
while `fs_read` offers the outline of a source file, and `unchanged` while `fs_read` says a file is
unchanged and the agent's provider can be told so (Claude only, `docs/tools.md`), and `memory` for
the turns of an agent whose first message held a digest of the memory (`docs/memory.md`, "The
digest"). The switches are
read when the turn ends. The statistics split by it, so that the same period can be compared with
and without each optimisation on real use, without spending quota on replayed tasks. Rows recorded
before the list existed read as empty.

## The cache

Two shares say the cache, each named for what it is: **read from the cache**, the part of the
context (`input + cache_read + cache_write`) that was read from it, the hit rate; and **cache
reads**, the part of the weighted tokens that were cache reads, what the reads cost. The first is
high when the cache works; the second says how much of the bill it still is.

## The small model and the cache

The cache is read only for the part of a prompt that is the same as a recent one, and only when
that part is long enough: below the model's minimum, nothing is written to the cache and nothing is
read from it (Claude Haiku 4.5 needs 4,096 tokens, the most recent models 512 to 1,024; OpenAI's
1,024). The work that runs on a small model (Haiku, measured on a week of real use) is:

- **the Auto judge**: one question per call it judges, its instructions first, the same text every
  time (the fixed part and the user's guidance), then the call. Those instructions are about 550
  tokens, guidance of 4,000 characters at most included: under Haiku 4.5's minimum. What follows
  them changes with each call: only a judgement whose prompt repeats a long part of the previous
  one, while it is in the cache, reads anything;
- **the compactor**: its instructions are about 500 tokens, and the rest of its prompt is the
  transcript since the last compaction, which no other compaction shares. A long one is written
  to the cache and never read back;
- **in sessions and reviews**: the short requests Claude Code makes to its small model for its own
  needs, beside the agent's model, which Flottille does not write and which are counted with the
  turn they were part of.

None of them has a part long enough that comes back: their 0 % read from the cache is no fault,
and the instructions of the judge and the compactor stay a stable text placed first, so that a
model that caches shorter prompts reads them. A part of a split whose turns are all Claude's and wrote nothing
to the cache and read nothing is said **too short to cache** (`too_short_to_cache`): Claude writes
to the cache whatever is long enough, so every prompt was under the minimum, which a share of 0 %
alone does not tell. A part with a turn of another provider never is: OpenAI caches by itself and
says no write, so its 0 tells nothing of a prompt's length.

## Where the tokens go

Each turn records what filled its agent's context at its end, in estimated tokens, from what the
daemon already knows of it: no provider says it, and nothing new is asked of one.

- **Instructions**: what the agent is told. A new agent, or one that goes on in a new session,
  starts with its instructions and the list of its tools, as Flottille gives them; each prompt
  it is sent then adds its text (the user's messages, the deliveries, a brief given again).
- **Files read**: the text of each result of `fs_read`, as the agent was given it.
- **Tool and command outputs**: the text of each result of its other tools, `run`'s output
  included, refusals and failures too. A call held for the user's answer counts the text it is
  answered at once (the placeholder that says it is held); its result, delivered later, comes
  in a prompt and counts among the instructions, as the reports of the agents it launched do.
- **Reasoning and replies**: the output tokens of each of its turns, as the provider counted
  them, added once the turn ended: thinking a provider leaves out of the next request is counted
  as if it stayed.
- **Compactions**: the summary a compaction by Flottille started a new session from, carried by
  its first prompt: after it, the context holds that, the instructions, the tool list and what
  comes next. The CLI's own compaction says no size: after it, the context starts again from
  the instructions and the tool list alone.
- **Memory**: the digest of the memory a root's first message held (`docs/memory.md`, "The
  digest"), and again in the first prompt of a session that replaces it.

A text is counted as 4 characters a token, as the compaction counts it: every part but the
replies is an estimate. What filled the context before the daemon started is read once from the
agent's last row.

A turn's weighted tokens are split by it: its output (`5 × output`) is the agent's own replies;
the rest, what it paid to read its context, is shared by the parts in proportion to what its
context held. A turn of the compactor is all **compactions**; a turn of the Auto judge is all
**tool and command outputs**, the price of the calls it judged. Rows recorded before are **Not
recorded**.

## The weekly trend

Each week of the period from the first that had a turn or a refused call (the weeks between
included), its Monday in the machine's time zone: the cost per merged task of its
turns (a task with turns in two weeks is counted in each, with the cost it spent there), the cache
reads' share of its cost, the share of its finished tasks that failed, and the calls refused,
each with its change from the week before when that week had turns. A week whose turns ran with
other sets of optimisations (`tuning`, as the split by tuning reads them) than the last week with
turns before it is marked: a change of Flottille's is read against the curve. There is no outside
reference for a "normal" cost: the user judges it against their own history.

## The costliest tasks

The ten tasks that cost the most in the period, each with what explains it: its turns (a turn is
one, whatever the models it used), the calls of its agents refused, its compactions (the
compactor's turns in it), the share of its weighted tokens that files read and tool outputs filled,
how it ended, what filled its context, when its last turn started, and the session that cost it the
most, with its title and the bot it was for, which the window opens.

## Reading them

`usage.stats` ([`protocol.md`](protocol.md)), `flottille usage` ([`cli.md`](cli.md)) and the
**Usage** tab of Settings read the same numbers, over a period, of every project or of one, split
by day, hour, model, provider, role, tuning, effort, purpose, account, bot, project or session. The bots come the
costliest first, by their names. A split by session lists the
sessions that cost the most, by title, the costliest first: the first 20, the rest summed in one
part. Two splits joined (`purpose,effort`, `purpose,model`) split each part of the first by the
second: a table of the one by the other. The Usage tab shows the cost of a review beside the cost
per merged task, a bar per purpose with its share of the total, the costliest sessions, each
opening its session, and the tool calls refused or failed each week, so that the effect of a
project's rule can be seen. Under each week, folded, its ten most frequent reasons: by tool and by
the first sentence of what the agent was told, masked, with their count, each opening the session
of one of its calls, so that the rule or the tool that wastes turns is named. Above them, the weekly
trend, with the curve of the cost per merged task, where the tokens go, and the costliest tasks. A reason is found by
the call's key, which only Claude gives today: the refusals of another provider's agents, and
those whose answer the agent never reported, are counted under **No reason recorded**.

**The page of the settings** (#2707, not shown yet) says less at once and lets one go in: how much
over today, 7, 30 or 90 days, against the period before; a chart by hour, day or week, whose week
opens on its days, whose day on its hours, and whose hour says who worked in it; one list, by bot,
project, purpose, model or account, that adds up to the total, what cannot be given being a line of
its own; the costliest tasks; what filled the context; and, folded, week by week with why calls were
refused. A period is of whole days of the machine whose usage it is. What the cache did, the split by
tuning and the costliest sessions are left to `flottille usage`.

## Defaults taken, to confirm

- **A period counts the turns that started in it.** A task's cost over a period is the cost of its
  turns in that period, so that the totals are the sum of the tasks and `main`; a task that spans
  two periods is counted in each, with the part it spent there.
- **A task is its workspace's name.** A workspace removed and made again under the same name is
  one task. Its branch is the workspace's, or, once it is gone, the last its events say: the one it was
  created with, or the one a `git switch` or a rename gave it since. A pull request from a fork is
  not its own.
- **Days and hours are the machine's own**: a turn's day and its hour are those it started in, in the
  machine's time zone. An hour is said with its offset from UTC (`2026-10-25T02:00+02:00`): the one
  that comes twice as the clocks go back is two hours. Hours are read from the turns, nothing more is
  recorded for them.
- **The period before** is as long, and ends where the period starts: a change is read against it. A
  period may be of any length, a few hours included.
- **Each part of a split has its own tasks**: a task with turns in two parts is counted in both,
  with the cost it spent in each.
- **A purpose is read from the launch records** when the turn ends: Review's record of its reviewer
  and passes, walking up from the agent to its root. Nothing launches a routine yet, so no turn is `routine` today.
- **A turn recorded as `spec`**, by a release that had the specs (#2624), is counted as a `session`.
- **The walk stops at a parent on another machine**: an agent launched here by an agent of another
  machine is counted where it ran, as a `session`, whatever its parent there was for.
- **A judgement or a compaction whose turn did not end is not counted**: one that timed out or
  failed gave no answer, and no usage is known of it.
- **The effort is the one the agent said it took, or the one chosen**, as what an agent runs on is
  said (`tools.md`, "What an agent runs on"): an effort the user changes is counted from the turn
  after the agent took it.
- **Any two splits combine**, not only `purpose,effort` and `purpose,model`; the same one twice is
  refused.
- **The switches of a turn are read when it ends**: one flipped during a turn counts as it was at
  its end.
- **A judge's turn keeps no tuning**: the judge has no tool for an optimisation to act on.
- **A call refused for its input counts as refused** (`input_refused`, `events.md`), as a refusal
  of the gate does; a call the gate held (`held`) is not counted.
- **The first and the last week of a period are partial**: they count only their days in the
  period, and the Usage tab says so under its title rather than leaving them out.
- **A call is counted where it ran**, as a turn is: the call of an agent another machine launched
  here is in this machine's counts, like any call of an agent that runs here.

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
  recorded in that workspace, whatever agent took it: the root of a session, its children, the
  sessions it led.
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

- `session`: the user's session and the agents it launched, the sessions it led included (each is
  a session of its own);
- `review`: an agent of a review, its pilot or one of its passes, the agents Review launched
  (`extensions.md`, "Review"). The pass's title says the review's dimension (`Review: bugs`,
  `Review: security`), and each row keeps the review's pilot, which one review's agents share;
- `judge`: the Auto judge's turn, judging a call of a session's agent (`design.md` §7);
- `compaction`: Flottille's compactor summarising an agent (`design.md` §5.8);
- `routine`: a routine's run; nothing launches one yet, the word is kept for it;
- `spec`: a session Specs started, writing or developing a spec, and its agents
  (`extensions.md`, "Specs").

**`role` is not `purpose`.** The role is the kind of agent (`lead`, `worker`, the role a launch
named), what it is told to be; the purpose is the work it was launched for. A review's passes and
a session's child are both `worker`s; only the purpose tells the review apart.

The judge and the compactor are a model asked one question, not an agent of the tree: their turn
is counted in the session of the agent they judged or summarised, in its place, under their own
name (`judge`, `compactor`), and is none of the session's agents' turns (a ticket's time spent
leaves it out). A launch another machine asked for is judged here with no session of this machine:
its turn has an empty session.

## The effort

Each turn records the reasoning effort its agent ran with (`low` … `max`, the provider's own
words), or none, empty, when the agent had no such setting. The judge runs with none; the
compactor with the effort its settings give.

Rows recorded before the purpose and the effort were read as `unknown`, in both splits: never as
none, nor as a session.

## The cost of a review

Beside the cost of a task, the statistics give the cost of one review on average: the weighted
tokens of the turns of `review` over the number of reviews they were (a review is its pilot), how
many agents a review ran on average, the efforts they ran at, and its share of the cost per merged
task, so that "a review costs X % of a task" is read directly. A review's turns are in its task's
cost already: the share says how much of it.

## What was on: `tuning`

Each turn records the optimisations that were on during it, as a sorted, comma-separated list of
their names (empty when none was; none exists yet). The statistics split by it, so that the same
period can be compared with and without each optimisation on real use, without spending quota on
replayed tasks. Rows recorded before the list existed read as empty.

## Reading them

`usage.stats` ([`protocol.md`](protocol.md)), `flottille usage` ([`cli.md`](cli.md)) and the
**Usage** tab of Settings read the same numbers, over a period, of every project or of one, split
by day, model, provider, role, tuning, effort, purpose or session. A split by session lists the
sessions that cost the most, by title, the costliest first: the first 20, the rest summed in one
part. Two splits joined (`purpose,effort`, `purpose,model`) split each part of the first by the
second: a table of the one by the other. The Usage tab shows the cost of a review beside the cost
per merged task, a bar per purpose with its share of the total, and the costliest sessions, each
opening its session.

## Defaults taken, to confirm

- **A period counts the turns that started in it.** A task's cost over a period is the cost of its
  turns in that period, so that the totals are the sum of the tasks and `main`; a task that spans
  two periods is counted in each, with the part it spent there.
- **A task is its workspace's name.** A workspace removed and made again under the same name is
  one task. Its branch is the workspace's, or, once it is gone, the last its events say: the one it was
  created with, or the one a `git switch` or a rename gave it since. A pull request from a fork is
  not its own.
- **Days are the machine's own**: a turn's day is the day it started, in the machine's time zone.
- **Each part of a split has its own tasks**: a task with turns in two parts is counted in both,
  with the cost it spent in each.
- **A purpose is read from the launch records** when the turn ends: Review's record of its pilot
  and passes, Specs' record of the sessions it started, walking up from the agent to its root.
  Nothing launches a routine yet, so no turn is `routine` today.
- **The effort is the one chosen, or the one the agent said it took** at its start: an effort the
  user changes is counted from the turn after the agent took it.
- **Any two splits combine**, not only `purpose,effort` and `purpose,model`; the same one twice is
  refused.

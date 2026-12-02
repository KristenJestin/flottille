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

## What was on: `tuning`

Each turn records the optimisations that were on during it, as a sorted, comma-separated list of
their names (empty when none was; none exists yet). The statistics split by it, so that the same
period can be compared with and without each optimisation on real use, without spending quota on
replayed tasks. Rows recorded before the list existed read as empty.

## Reading them

`usage.stats` ([`protocol.md`](protocol.md)), `flottille usage` ([`cli.md`](cli.md)) and the
**Usage** tab of Settings read the same numbers, over a period, of every project or of one, split
by day, model, provider, role or tuning.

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

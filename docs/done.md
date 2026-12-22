# What was done

One read answers "what was done from Monday to Friday?" (#2247): of one project, of the projects of
a bot's scope or of every project; of everyone or of one person. An agent and a bot ask it with
`project {"action": "done"}` ([`tools.md`](tools.md), "The project"), the user with `flottille done`
([`cli.md`](cli.md)) and in the window, all through `done.show` ([`protocol.md`](protocol.md)).

## It is derived

There is no journal: nothing is recorded for it, so that nothing can be forgotten, and it holds for
a time before Flottille knew the project. Each read asks the forge, the tracker and git for the
period, and Flottille's own store for what it alone holds. The answer is Markdown for whoever reads
(the totals, what could not be read, then the lines) and the same facts as data.

A **period** is two days, both included (`from`, `to`), in the machine's time zone, 366 days at most;
without them, the last seven days, today included.

## Where each line comes from

| Line | From |
|---|---|
| A pull request merged | GitHub: `gh pr list --state merged --search "merged:<from>..<to>"` (author, `mergedAt`, `mergedBy`, its merge commit). Bitbucket Cloud: the merged ones that changed since `from`, each one's `activity`, whose first update to `MERGED` says when and by whom. Data Center: `closedDate`, and its `activities` for whom |
| A ticket closed or moved | Jira: `status CHANGED DURING`, then each work item's `changelog`, through its REST API with the project's tracker key; closed is a change into a status of the done category. GitHub: `gh issue list --search "closed:<from>..<to>"`, each one's history for who; it lists no reopening, so those Flottille saw (`item.changed`) are added |
| Time logged | Jira's worklogs of the period, of everyone, with the same key. GitHub keeps none |
| A commit with no pull request | The base branch's own line (`git log --first-parent`), brought up to date as for a new workspace; without the merge commits of the pull requests above, and each left asked of the forge (`commits/<sha>/pulls`) |
| A session that reported | `agent.reported`, a root's, its last one of the period |
| A bot's task done | Its task, its proof as its link |
| A decision | The memory's entries of type `decision` ([`memory.md`](memory.md)), dated when it was taken |

- **The ticket of a line** is the one its workspace is linked to, else the one its title, its text or
  its branch names: a key of the tracker's projects, or on GitHub an issue it says it closes.
- **What bounds a read**: 1,000 pull requests and issues, 500 work items, 2,000 commits of which 200
  are asked of the forge, 200 issues' histories. Past one, the answer says so. An answer past what a
  link to another machine carries leaves its oldest lines out, said; the totals count them all.

## What could not be read is said

A source that fails (a forge signed out, no tracker key, a machine that is off) is a line of `Not
read`, with why; the others are read all the same. A source that is read in part says which part.

- Without the forge, the pull requests Flottille stored with their merge date are listed; the
  commits are not, since which came with a pull request is not known.
- Without Jira's key, the moves of tickets Flottille saw are listed, dated when it saw them.
- Someone the source does not name is never guessed: `by someone not named`.

## One person, several names

Git says an e-mail, a forge a login, a tracker an account. They are **one person when they have an
e-mail in common, else a login**, whatever the case; an Atlassian account is the same on Jira and
on Bitbucket Cloud. What ties an e-mail of git to a login is GitHub itself (the author it gives a
commit, asked once per e-mail), or the address it gives in place of the person's own. A name alone
never matches: those only one source names, while another has some too, are listed apart
(`Not matched`), and each stays a person of its own.

- **You**: the accounts the machine is signed in as (the forge's, Jira's key's) and git's
  `user.email`. The sessions, the bots' tasks and the decisions are yours.
- **`by`** takes `me`, a login, an e-mail, or a name (whole, or words of it when they are one
  person's). Several people are refused, named. A pull request is its author's, a ticket's move is
  who moved it.

## Machines are one

The answer is the same from any of the user's machines. The one asked reads the forge, the tracker
and git; it then asks each other machine that runs agents for its part (a call between daemons,
`work-done`): its sessions, its bots' tasks, its decisions, and **the sources the first could not
read**, so that a tracker key only one machine has serves them all. A line two machines read is one
line. A project only another machine has is read there. What a bot did is asked of the machine it
runs on. A machine that is off, or of a version that cannot say it, is a line of `Not read`.

## In the window

- **Done**, the last tab of a project's page, and **What was done** in a bot's "⋯", a dialog: a
  period (7, 14 or 30 days, or two dates), a person among those seen, the lines by day or by ticket,
  the totals, what could not be read, and **Copy as Markdown**. A line opens its page; a session its
  own. It is read when it is first shown, when one of these changes, and on **Read again**.
- **Pull requests** says who merged each and when, and keeps those of one author, or merged in the
  last 7, 30 or 90 days ([`items.md`](items.md)).

## A routine

A routine's brief is enough (`Each Friday, tell me what was done this week`): the read is allowed in a
read-only routine, and a bot's routine asks it of its scope.

## Tests

`crates/flottille/tests/done.rs` (a fake `gh`, a fake Jira, a throwaway clone, two people over two
weeks), `remote_done.rs` (two machines) and `window_done.rs`. The answers of Jira's `changelog` and
`status`, and of Bitbucket's `activity` and `commit/<sha>/pullrequests`, are taken from Atlassian's
documentation, not from a real site: **the maintainer checks one week of theirs**.

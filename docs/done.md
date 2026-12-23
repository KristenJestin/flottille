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
| A commit with no pull request | The base branch's own line (`git log --first-parent`), brought up to date as for a new workspace; without the merge commits of the pull requests above, and each left asked of the forge (`commits/<sha>/pulls`): one that came with a pull request **merged into that branch**; an open release that holds it, or a merge elsewhere, hides nothing |
| A session that reported | `agent.reported`, a root's, its last one of the period |
| A bot's task done | Its task, its proof as its link |
| A decision | The memory's entries of type `decision` ([`memory.md`](memory.md)), dated when it was taken |

- **The ticket of a line** is the one its workspace is linked to, else the one its title, its text or
  its branch names: a key of the tracker's projects, or on GitHub an issue it says it closes.
- **The totals** count tickets, not moves: one moved three times is one ticket moved.
- **What bounds a read**: 1,000 pull requests and issues, 500 work items, 2,000 commits of which 200
  are asked of the forge, 200 issues' histories. Past one, the answer says so. An answer past what a
  link to another machine carries leaves its oldest lines out, said; the totals count them all.

## What it costs

A forge's limit is the account's, shared by every machine and every agent.

- **What never changes is asked once** for the daemon's life: how a commit came, who closed an issue
  at a moment, the login of an e-mail, the activity of a merged pull request.
- **What a period said is kept 5 minutes** (one when a source could not be read), by its days and its
  scope: grouping it or keeping one person of it asks nothing. What this machine's store holds is read
  each time. What is a minute old says so (`read 3 minutes ago`, beside **Check again** in the window);
  **Check again**, `--fresh` and an agent's `fresh` go past what is kept.
- **A commit of the last hour that came with no pull request is asked again**: its forge may link it
  later. What is left of GitHub's limit is read again every 50 of these calls.
- **Six calls at once**, whatever the projects, the repositories and the clients that ask.
- They are **the daemon's own reads** for GitHub's reserve ([`forges.md`](forges.md), "GitHub's limit"):
  near the limit they wait, and what is left is the agents' and the user's.
- **A read replaced by another is dropped**: a client says its `view`, whose new read ends the one
  before (`replaced`), unless both want the same period.

## What could not be read is said

A source that fails (a forge signed out, no tracker key, a machine that is off) is a line of `Not
read`, with why (one reason for two sources is one line); the others are read all the same. A source that is read in part says which part.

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
(`Maybe the same person`), and each stays a person of its own.

- **You**: the accounts the machine is signed in as (GitHub's, Bitbucket Cloud's, Jira's key's; Data
  Center does not say) and git's
  `user.email`. The sessions, the bots' tasks and the decisions are yours.
- **`by`** takes `me`, a login, an e-mail, or a name (whole, or words of it when they are one
  person's), or a person as an answer said them, with all their identities: a period that holds
  nothing of theirs still knows them (`Nothing by Maya Lind in this period`). Several people are refused, named. A pull request is its author's, a ticket's move is
  who moved it.

## Machines are one

The answer is the same from any of the user's machines. The one asked reads the forge, the tracker
and git; it then asks each other machine that runs agents for its part (a call between daemons,
`work-done`): its sessions, its bots' tasks, its decisions, and **the sources the first could not
read**, so that a tracker key only one machine has serves them all. A line two machines read is one
line, and the moves of tickets Flottille saw go once a machine read the tracker. A project only
another machine has is read there. **Two projects are the same by their remotes**, never by their name
([`remote.md`](remote.md), "The same project"): another of the same name is said, or, with every
project asked, listed as `app (server)`. What a bot did is asked of the machine it runs on, and of its
tasks alone: with a project named, those known to be of it. A project whose file cannot be used is
said. A machine that is off, or of a version that cannot say it, is a line of `Not read`.

## In the window

- **Done**, the last tab of a project's page, and **What was done** in a bot's "⋯", a dialog: a
  period (7, 14 or 30 days, or two dates), a person among those seen, the lines by day (the
  newest first; what is copied keeps the order of time) or by ticket (each says what happened to it),
  the totals, what could not be read, and **Copy as Markdown**. A line opens its page; a session its
  own, a bot's dialog closing first. It is read when it is first shown, when one of these changes, and
  on **Check again**; the wait takes the place of the totals and the lines at every read. The two dates
  start as the days shown, are read once both are whole and in order, and say what is wrong under
  their field. The days are this machine's, whichever machine reads them. Fifty lines are drawn at a
  time (**Show more**, or the page's end in sight), those of a folded group not counted. What was chosen is kept while the window is open.
- **Pull requests** says who merged each and when, and keeps those of one author, or merged in the
  last 7, 30 or 90 days ([`items.md`](items.md)): offered where a date is known (Bitbucket Cloud's list
  says none), with how many have none.

## A routine

A routine's brief is enough (`Each Friday, tell me what was done this week`): the read is allowed in a
read-only routine, and a bot's routine asks it of its scope.

## Tests

`crates/flottille/tests/done.rs` (a fake `gh`, a fake Jira, a throwaway clone, two people over two
weeks), `remote_done.rs` (two machines) and `window_done.rs`. The answers of Jira's `changelog` and
`status`, and of Bitbucket's `activity` and `commit/<sha>/pullrequests`, are taken from Atlassian's
documentation, not from a real site: **the maintainer checks one week of theirs**.

# Items

Every pull request and every ticket of a project, kept up to date by the daemon on its own, so
that a client lists them at once, the events say what changed, and what waits on a forge or a
tracker filters one stream instead of each reading it again. Part of the milestone "Forges and
tickets" (`docs/design.md` §13), after [`forges.md`](forges.md) and [`tickets.md`](tickets.md),
whose command lines, rules and parsing it reuses: the user's own `gh`, `bkt` and `acli`, spawned
without a shell, no token ever read, everything masked before it is stored.

## What is read

A project is read only for what it **declares**: the pull requests of each repository whose forge
is declared (`forges.md`, "The forge of a repository"), and the tickets of its tracker
(`tickets.md`). A project that declares neither is never read; a repository whose remote leads
elsewhere than its declared forge is refused as `forge` refuses it, and said as that source's
problem.

**All** of them, whoever opened them and whatever their state: every pull request of a
repository, every issue of the tracker's repository, every work item of each Jira project of the
tracker.

## Stored

| Table | What |
|---|---|
| `items` | One row per pull request or ticket: `project`, `kind` (`pull`, `ticket`), `source` (`github`, `bitbucket`, `jira`), `repository` (the project's path of it; empty for Jira), `key` (its number, or its Jira key), `title`, `state`, `author`, `assignees`, `labels`, `url`, `updated_at` (when the forge says it last changed, kept in RFC 3339 UTC, `2026-11-01T10:00:00Z`, whatever form the source writes it in, so that the newest sorts first), `seen_at` (when Flottille last read it, in ms), `mine`, and `details` (JSON) |
| `item_checks` | The checks of a pull request, in order: `name`, `state` (`passing`, `failing`, `pending`, `skipped`), `started_at`, `ended_at`, `link`, `outcome` (how a failing check ended, in the forge's own word lowercased: `failure`, `error`, `startup_failure`, `cancelled`, `stopped`, `timed_out`…; none otherwise). The CI moves without the pull request's `updated_at`, so it is kept beside it |
| `fetch_cursors` | Per project and source (`kind`, `target`: a repository's path, or `tracker`): `cursor` (when the last complete round started), `round_at` (when the last round started), `failures` (in a row), `problem` (why the last one failed), `first_at` (when its first round started), `note` (what the last round could not read: a list cut at its cap, `mine` unknown) and `cut` (a list of it was cut at its cap once: the next rounds list what changed alone, so what was past it stays unread) |

- **`state`** is `open`, `draft`, `merged` or `closed` for a pull request, `open` or `closed` for
  an issue, and for a Jira work item `closed` once its status is in the done category
  (`fields.status.statusCategory.key` is `done`), `open` otherwise; its status itself is in
  `details.status`.
- **`details`** holds what is proper to a kind or a source: of a pull request `head`, `base`,
  `head_commit`, `mergeable`, `review`, once merged `merged_at` (RFC 3339) and `merged_by` as far as
  its forge says them (Bitbucket Cloud's list says no date; one GitHub gave none of is `null`), the number of its `comments` and `reviews`, and on
  Bitbucket its `reviewers`; of an issue the number of its `comments`; of a work item its
  `status`, `type`, `priority` and status `category`, and, once a subscription followed it, the
  number of its `comments`. A pull request or an issue whose details
  were read also has its `description` (what its author wrote, `""` when nothing; a Bitbucket
  pull request has it from its list too) and its `discussion`: its comments, then its reviews,
  each `{kind, author, bot, by_agent, state, body}` (`kind` is `comment` or `review`, `state` a
  review's verdict, `body` the text without Flottille's mark, `by_agent` when an agent of
  Flottille posted it), which the window's detail shows. They are cut as a ticket's are: the
  description at 20,000 characters, each body at 4,000, and only the newest 30 of the discussion
  kept, `discussion_older` counting the ones left out. An item the forge no longer has, or an
  issue transferred to another repository, is `closed` with `details.removed: true`.
- **`mine`**: opened by, or assigned to, the user the forge says it is signed in as: GitHub's
  `gh api user` (`login`), asked once per daemon, for pull requests and issues alike; Bitbucket
  Cloud's `bkt api /user` (`display_name`, assumed from Atlassian's REST documentation). Jira's
  are those a second search of the same window finds with `AND (assignee = currentUser() OR
  reporter = currentUser())`, so that no user is ever read of `acli` (of `acli jira auth status`,
  only the `Site:` line is read); a third, with `AND assignee = currentUser()`, says which of them
  are assigned to the user (`details.assigned_to_me`), not only reported by them: one the user
  reported and someone else holds blocks the session waiting on it (`design.md` §10). While GitHub or Cloud does not say who the user is (`gh api
  user` failing), an item keeps the `mine` it had, a new one is not `mine`, and the user is asked
  again at the next round; once it is known, the stored items it was not said of are said again. Bitbucket Data Center says no user in what `bkt` gives: its
  pull requests are never `mine`, and its source's `note` says so. A Jira search that answers
  only `null`s fails the round (never "none of them"), one with some has them left out and
  counted in the developer log (`developer.md`, `items`). When the source cannot tell which items
  are the user's (Data Center; GitHub or Cloud not saying who; Jira's `currentUser()` search
  failing), `items.list` says why in the source's `mine_unknown`, and the window's "Mine only"
  is disabled with that reason.
- Every text is masked before it is stored, as every output is (`flottille_core::secrets`).
- A project's items and cursors go once its file is gone (`project.remove`, or by hand), and a
  source's once the project no longer declares it (a repository removed, its forge or the tracker
  unset), at the next sweep, which says `items.forgotten` for each source whose items went. A round that ends once its project is gone has the next sweep
  compare again, so that what it wrote between its last check and the removal goes too.

## Fetched incrementally

A **round** of a source asks only what changed since its cursor, less five minutes
(`items::OVERLAP_MS`), so that what changed while the last round ran, or a forge whose clock is a
little behind, is not missed; what it reads again unchanged emits nothing. **The overlap is the
only guard** against a search index late behind its forge and a clock skewed: what is changed
more than five minutes before it shows in the search, or on a clock more than five minutes
behind the daemon's, is missed until it changes again (or, for an open GitHub item, until the
hourly comparison below). A source's first round
(no cursor) reads everything. The cursor moves only when a round worked.

**The list is cheap; the details are read one item at a time, and only where they are worth it.**
The list asks no check, review nor comment, which a list of the whole history cannot carry
(GitHub's GraphQL times out on it). An item's details (its checks, reviews and comments) are read
when it is **open** or when it **changed** since it was stored, and never at a first round for a
merged or closed one: a first round of an old repository lists its closed history cheaply and
reads in full its open items alone. **What a round reads is stored every 25 items**
(`items::BATCH`): one that fails halfway keeps what it read, and the next reads again in full only
what was left, its cursor not having moved.

| Source | The list | The details of one |
|---|---|---|
| GitHub pull requests | `gh pr list -R github.com/<owner>/<name> --state all --limit 1000 [--search "updated:>=<cursor>"] --json number,title,state,isDraft,headRefName,headRefOid,baseRefName,url,author,assignees,labels,updatedAt,createdAt,reviewRequests,mergedAt,mergedBy` | `gh pr view <n> --json <the fields of forge show>`, read with its parser (`Pull::of`) |
| GitHub issues | `gh issue list -R … --state all --limit 1000 [--search "updated:>=<cursor>"] --json number,title,state,author,assignees,labels,url,updatedAt,createdAt`; only the tracker's repository's issues are kept, as `tickets list` keeps them | `gh issue view <n> --json comments,body` |
| Bitbucket Cloud | `bkt api /repositories/<w>/<r>/pullrequests --param pagelen=50 --param sort=-updated_on --param state=OPEN --param state=MERGED --param state=DECLINED --param state=SUPERSEDED [--param q=updated_on>="<cursor>"]`, page after page up to 1,000, the filter and the order as `--param`, never in the path (#245) | as `forge show` reads it (its commit statuses, reviewers, comments, conflicts) |
| Bitbucket Data Center | no filter in what `bkt` reads: every **open** pull request, `bkt api /rest/api/1.0/projects/<p>/repos/<r>/pull-requests` page after page (`limit`, `start`) up to 1,000; one stored open that left the list is read by itself (`…/pull-requests/<id>`) to say whether it was merged or declined, a 404 making it removed | as `forge show` reads it, only when its `version` or `updatedDate` moved since it was stored |
| Jira | for each project of the tracker, `acli jira workitem search --jql 'project = "<KEY>" [AND updated >= "-<n>m"] ORDER BY updated DESC' --fields key,summary,status,assignee,reporter,labels,issuetype,priority --json --paginate --limit 10000`, once `acli` is checked to be on the tracker's site (`tickets.md`, "The Jira site"), then the same search with `AND (assignee = currentUser() OR reporter = currentUser()) ORDER BY updated DESC` and `--fields key,summary` for `mine` (asked `key` alone, `acli` prints `null` for each work item), and with `AND assignee = currentUser() ORDER BY updated DESC` for `details.assigned_to_me`. Every page is read up to 10,000 work items a project; beyond, the source's `note` says the list is cut, as do the developer log (`cut`) and `tickets list` | `acli jira workitem view <KEY> --json --fields comment,attachment`, read as `forge show` reads a work item's comments (`tickets.md`), **only for a work item a subscription to its comments follows** (one open or changed, as for any item), the search holding the rest |

- **A merged pull request stored before its merge date was kept has none**: it is not listed again
  for it, which would cost the account's limit; a period is read on the forge ([`done.md`](done.md)).
- **The checks of an open pull request whose CI still runs** are read again at every round, even
  when the pull request did not change, whether its list showed it again or not (Data Center
  lists every open one each round) (on GitHub only when they moved, [`forges.md`](forges.md), "One
  read for every reader"; `items.refresh` reads them, `gh pr view <n> --json statusCheckRollup`; on Bitbucket
  `bkt pr checks <id> --json`); those of a merged or closed one never are again. A read of them
  that fails is said once in the daemon's log for that pull request, and tried again at the next
  round.
- **A push read before its checks exist**: an open pull request read with no check right after its
  head changed (or just opened) has its checks read again as above, 1, 2, 4 and 8 minutes after,
  at the first round from then on (5 and 10 minutes after with no window), until some are there:
  four reads at most, none later than 15 minutes, but for the first when the rhythm is slower. A
  repository without CI is then asked no more until its next push. `details.checks_awaited` holds
  `since` and `reads` meanwhile; `items.refresh` reads them at once and is not counted. Checks that
  started and ended since it was read with none are `item.checks`, as any other end.
- **Once an hour, a GitHub source compares its stored open items with its open list**
  (`gh pr list` or `gh issue list -R … --state open --limit 1000 --json number`), since a deleted
  or transferred item never shows again in a search of what changed: each stored open one missing
  from it, and not listed by the round, is read alone (`gh pr view` or `gh issue view <n> --json
  <the list's fields>`). Not found, or answering with another repository's url (transferred), it
  is `closed` with `details.removed: true`; merged or closed, it takes its state. An open list cut
  at its cap compares nothing. The hour is kept in the daemon's memory: a daemon started again
  compares at its first round after a source's first. Bitbucket has none to compare: Data Center
  reads every open one each round, and Cloud deletes no pull request. Jira's are not compared yet.
- **Only the pull request itself not found makes it removed**: on Bitbucket, a part of it not
  found (its checks, its comments) while its own page is found keeps what is stored of it, and is
  said in the daemon's log.
- **A list cut at its cap** (GitHub's search gives 1,000 results at most; Bitbucket's pages stop at
  1,000; Jira's at 10,000 a project) says so in its source's `note`, which `tickets list` repeats. An item first seen later, once the history moved, is
  stored without `item.opened` when it was made before its source's first round (`first_at`).
- **The cursor is a time** in milliseconds on the daemon's clock. GitHub and Bitbucket take it as
  RFC 3339 in UTC (`2026-11-01T10:00:00Z`). Jira takes it as **minutes before now**
  (`updated >= "-12m"`, rounded up): a date in JQL is read in the time zone of the user's Jira
  profile, which Flottille does not know, while a relative time is the same everywhere.
- **A round whose items cannot be stored** waits as one that failed to read, and says why.
- **A project removed during a round** keeps none of what the round read: nothing is written once
  its file is gone.
- **Assumed, and the maintainer checks it on a real forge**: that `gh pr list --search` and
  `gh issue list --search` take `updated:>=<RFC 3339>` with `--state all` (GitHub's search
  documents the qualifier; `gh` adds no state qualifier for `all`); that `bkt api` passes repeated
  `--param state=…` and a `q` holding quotes as query parameters, encoded, and that Bitbucket's
  filter takes `updated_on>="<RFC 3339>"`; that Cloud's pull request object says
  `author.display_name`, `updated_on` and `created_on`, and `/user` says `display_name`; that Data
  Center's says `version`, `updatedDate` and `createdDate` in milliseconds; that `acli … search
  --paginate --limit 10000` reads every page up to that many (`acli` documents no page size, nor
  how the two flags meet; a real site was seen to take `currentUser()` and to print, with
  `--fields key,summary`, Jira's REST issue with `key` at its top), and its fields hold `reporter`,
  `issuetype` and `priority` in Jira's REST shape (`updated` and `created` are refused by
  `--fields`: a work item has a date only when `acli` prints one, `tickets.md`); that `gh api user` prints
  the user's `login`; that `gh pr view` and `gh issue view` say "Could not resolve to" for a
  number the repository no longer has.

### What a round costs

| Source | A first round | A round after it |
|---|---|---|
| GitHub pull requests | `gh auth status`, 1 conditional request, 1 list, 1 `gh pr view` per open pull request, `gh api user` once per daemon | 1 conditional request, free while nothing changed; 1 `gh pr view` per changed one (and 1 list when more than 30 changed); per open one whose CI still runs, 2 conditional requests and 1 `gh pr view` when its checks moved; per push read with no check, those of a CI that runs, four times at most; once an hour, 1 open list and 1 `gh pr view` per stored open one missing from it |
| GitHub issues | `gh auth status`, 1 conditional request, 1 list, 1 `gh issue view` per open issue | 1 conditional request, free while nothing changed; 2 `gh issue view` per changed one (and 1 list when more than 30 changed); once an hour, 1 open list and 1 `gh issue view` per stored open one missing from it |
| Bitbucket Cloud | the contexts, 1 page per 50 pull requests, about 4 calls per open one (its checks, the pull request, its comments, its diffstat), `/user` once per daemon | the contexts, 1 page per 50 changed, about 4 calls per changed one, 1 checks read per open one whose CI still runs, 4 at most per push read with no check |
| Bitbucket Data Center | the contexts, 1 page per 50 open pull requests, about 3 calls per open one | the contexts, 1 page per 50 open, about 3 calls per changed one, 1 per stored open one that left the list, 1 checks read per open one whose CI still runs, 4 at most per push read with no check |
| Jira | `acli jira auth status`, 2 searches per project of the tracker, 1 `acli … view` per followed work item | the same, the view per followed work item that changed |

## Rhythm

- **Every minute while a window is connected** to the daemon (a connection that called
  `events.watch` with `client: "window"`), **every 5 minutes otherwise**; both in the daemon's
  configuration, `$XDG_CONFIG_HOME/flottille/daemon.toml`, read again once its file changed:

  ```toml
  [items]
  window_minutes = 1
  minutes = 5
  ```

- A source is due once its rhythm has passed since its last round started. The sweep (every 5 s)
  starts the rounds due, one project at a time, its sources one after the other.
- **GitHub's limit**: a source whose reads wait for it says so in its `problem`, which is no failure
  and no longer wait ([`forges.md`](forges.md), "GitHub's limit").
- **A source that fails** (its command line missing or signed out, the network
  down, an answer not in the shape expected) waits twice as long after each failure in a row, up
  to 16 minutes (or its rhythm, when longer), and says why: its `problem` in `items.list`'s
  `sources`, and the daemon's log once when it starts being so. The other sources of the project
  go on.
- **After a sleep** of the machine, the first sweep finds every source due and catches up from
  its cursor: nothing that changed meanwhile is lost.
- `items.refresh` makes a round of every source of the project now, whatever its rhythm.

## Events

Each round compares what it read with what is stored and emits, in the same transaction as it
stores it (`docs/events.md`): `item.opened`, `item.changed` (with what changed: `state`, `title`,
`assignees`, `labels`, `status`, and by name alone its `description`, its `discussion` and its
`checks`), `item.commented`, `item.reviewed`, `item.approved`, `item.checks`, `item.merged`, `item.closed`. **A
source's first round stores without emitting.** A source forgotten says `items.forgotten`, once.

## Who did it

A round finds a change by comparing two reads, which does not say who made it. For an event that
someone made (`item.closed`, `item.merged`, and the `state`, `status` and `assignees` of
`item.changed`), the round reads the source's history **once for that item, only when it found such
a change and a subscription waits for that item** (never on a poll that found none, never once per
event, never for an item no one is told of: its change needs no author), and keeps the author in
the event's `actor` (`docs/events.md`): `{name, bot, you}` as the source shows the person (a GitHub
login; `bot` for an app, `you` for the account the user is signed in as, through which the agents
work too), or `{"unknown": true}`. The read keeps only the events that say who made a change
(`--jq`), not the whole history.

**An author the source does not give is `unknown`, never guessed**: the history cannot be read
(the sign-in has no right to it, the call failed: the round goes on, the event is stored all the
same, and the daemon's log says it once per repository and reason), it holds no event that says
that change, or the only ones that do are older than the round before (the events lag the read of
the item: last year's closing is not this round's), or two people made the one change (two
assignees added by two people). A merge whose `gh pr view` names the merger is said from it, with
no read of the history.

The subscriptions say it (`by Maya`, `by stale[bot] (a bot)`, `by someone the tracker does not
name`); a bot's change is not delivered to a subscription `from: people`.

**A change an agent made says so** (`closed by an agent (bench)`, as a comment says it was posted
by one). An agent works through the user's own sign-in, so no tracker can tell it from the user:
Flottille records what its tools write, once the forge or the tracker took it, with the agent and
the time (`posts`, kind `change`, [`forges.md`](forges.md), "What Flottille posts is recorded"): a
`tickets` `close`, `reopen`, `status` and the assignees an `edit` puts on or takes off an issue,
and a `forge` `merge`, `close`, `reopen` and the draft an `edit` makes ready or not. A change the
round finds is an agent's when it matches such a record: **the same item, the same kind of change,
the same new value** (a status or a login as the tracker spells it, in any case), written **after
the start of the round before it** (Flottille's own clock dates the records: the overlap of the
polls is for the forge's, so a record serves the round that follows the write and not the later
ones: a change the user makes minutes after an agent's is not credited to the agent); else it is
the tracker's actor, as above. Each thing a change did is matched (an `item.changed` that adds two
assignees needs both, by one agent, or it is not the agent's). Three refusals keep it from being a guess: the tracker
naming **a bot**, or **another account than the user's own**, for the change says it was not the
agent, which works through the user's account and no other (a bot refutes whatever is known of the
user's account; a named teammate refutes only when that account is known, so **without it**, on
every Bitbucket Data Center pull request, a named teammate does not refute); the tracker dating the
change it names **more than a minute after the write** says it is another's, made after; and an
item with no round before it (nothing to date the write against) credits no one. An agent is named
by its session's title, else its id; the event's `actor` is then `{"agent": "bench", ...}` with what the tracker said, and the
change is not delivered to a subscription `from: people`. A Jira assignment is not recorded: the
tool gives an account, and no event names it back; a Jira `close` records `state:closed` only, so
the status change it makes (to Done, say) is said as the tracker's (`unknown` on Jira). A change
made by hand, or by an agent in another way, stays the tracker's.

| Source | Where the history is read | |
|---|---|---|
| GitHub issues and pull requests | `gh api repos/{owner}/{repo}/issues/{n}/events --hostname github.com --paginate --jq …` (the `closed`, `reopened`, `assigned`, `unassigned`, `merged` events and their `actor`; for a pull request the same endpoint), the events since the round before it | the newest event that says the change; an assignment is the one that names the assignee |
| Jira | none, **from the documentation alone, not from a real `acli`** (not installed where this was written): its reference page lists `acli jira workitem view` with `--fields`, `--json` and `--web` only, with no changelog nor `expand`, and `acli` has no REST command (read 2026-12-02, and again 2026-12-03 for #1625: `workitem view` takes `--fields`, `--json` and `--web`; the changelog is REST's `expand=changelog`, which `acli` does not reach; Atlassian's newer Teamwork Graph CLI is said to have changelog commands, not checked) | `unknown` |
| Bitbucket Cloud (`bkt`) | `bkt api /repositories/{owner}/{repo}/pullrequests/{id}` (`closed_by`, `state`, `updated_on`): who merged or declined it, when it is not open | the one `closed_by` names; a status or an assignment is not said there: `unknown` |
| Bitbucket Data Center (`bkt`) | `bkt api /rest/api/1.0/projects/{p}/repos/{r}/pull-requests/{id}/activities` (`MERGED`, `DECLINED`, `REOPENED`, with their `user` and `createdDate`), already read for the comments | the newest of them that says the change, after the round before it; the sign-in's own account is not known there, so `you` is never said |
| GitLab | no GitLab source of items | |

A live read (`tickets show`, a subscription reading what is so now) stores what it read with no
`actor`: it asks no history, and says nothing of who.

## What reads this stream

What waits on a forge or a tracker filters these events and reads this store instead of reading
again on its own (#257):

- **The subscriptions** (`docs/design.md` §5.6): a subscription to a pull request (`forge`
  `subscribe`) or to a ticket (`tickets` `subscribe`) is a filter on the `item.*` events of its
  item, offered once they are stored; it holds no read of its own. A pull request's `item.checks`
  is its `checks`, `item.reviewed` its `review` (each new review, or, on Bitbucket, each new
  verdict, `verdicts`), `item.approved` its `approved` (the pull request's decision became approved, judged against the
  decision the item held before the round), `item.commented` its `comment`, `item.merged` and
  `item.closed` its
  `merged` and `closed`. A ticket's `item.commented` is its `commented`, an `item.changed` of its
  `status` or of its `state` (a reopening) its `status`, one of its `assignees` its `assigned`,
  `item.closed` its `closed`. The failed jobs' logs a `checks` delivery summarises are read then (three at most), after
  the round, which does not wait for them; an event that comes for the subscription while they
  are read (a comment) is kept and delivered with the checks, after them. Each read that holds
  events is one delivery, and the subscription goes on until its item ends (`item.merged`,
  `item.closed`); the deliveries of a round ring each agent once, at the round's end.
- **A run an agent follows** (`forge` `run`, [`forges.md`](forges.md), "Following a run") is read
  by the round of its repository's pull requests, after them and whatever they gave: one request
  a run, none when no run is followed there. It is no item and stores nothing but what its
  following last said (a wait, a read that failed).
- **What changed with no event of its own is no event of a subscription**: an `item.changed` that
  names only a `description`, a `discussion` or `checks` delivers nothing, and `items.forgotten`
  neither delivers nor ends a subscription to an item of that source: it ends at its deadline, when
  the agent gave one, or hears its item again from the rounds after the first of the source
  declared again.
- **Their latency is the rhythm** above: a minute while a window is connected, five otherwise. A
  subscription that needs to hear sooner has no faster rhythm of its own (a follow-up, if one
  needs it).
- **`forge list` and `tickets list` and `search`** answer from the store once a round of the
  source worked, with its age (`as of 40 s ago`, from when that round started) and its problem
  when the last round failed; a source no round read yet is read from the forge or the tracker
  as before. A `search` finds the words in the titles: the store keeps no description, and its
  answer says so (`matching "sign" in their titles (not their descriptions nor comments)`).
- **`forge show` and `tickets show` read live** (one item) and store what they read over what the
  store holds of it, with the events a round would emit of it, so that the next round compares
  with that; so does `forge subscribe` and `tickets subscribe` before the subscription opens, so
  that what is so then is no event. What a live read does not say (its author, labels and
  assignees, when it changed, a Jira state) is kept, as are the links of its checks; a pull
  request found again is no longer `removed`. **One no round stored yet** (made since the last
  round, by `forge create` or `tickets create`, or too old to be listed) is stored as the live
  read found it, once its source had a first round, so that what happens to it before the next
  round is an event of that round; it is `item.opened` as in a round, only open and not made
  before that first round (a live read says no creation time: an open one is opened). Its
  assignees and labels, which a live read does not say, are no change then. A Jira work item's live
  read says its status category (`fields.status.statusCategory.key`, the same `view` that gives
  its status), so its state is the rounds' (`done` is `closed`, any other `open`): one no round
  stored is stored then. It is not when Jira gives no category, the live read then saying no state.
- **A live read takes the project's round lock before it reads**, so that no round lands between
  the read and its write and none is written over by an older read: `show` reads without storing
  while a round runs (the round stores a read of its own), and holds the lock for its one read,
  not for the logs and runs it reads after. `subscribe` never waits behind a whole round (a round
  holds the lock for every source, minutes for a big project's first): it reads without the
  lock, then waits for it three seconds at most (`items::LIVE_WAIT`), and stores its read only
  when it got it and nothing wrote since its read started (the lock counts what wrote under it);
  otherwise it stores nothing, and the round running or just run stored what the next ones
  compare with. Its answer says when the rounds do not see the item yet: its source had no
  complete round, or the item is not stored (a Jira work item made since the last round).
- A subscription made before this, stored with what its own watch saw, is carried over as it is:
  its target names the same pull request, the next rounds' events are offered to it, and what its
  watch saw is no longer read.

## The protocol

- `items.list {project, kind?, state?, repository?, mine?, author?, merged_since?, merged_until?}`: the stored items, the most recently
  changed first, each with its checks and `seen_at` but without its `description` and
  `discussion` (`items.show`'s), and the project's `sources`, each with its cursor and problem,
  and `mine_unknown`: why its last round could not tell the user's items, `null` when it could.
- `items.show {project, kind, id, repository?}`: one stored item, its texts included.
- `items.followed {project}`: how many are open, `at_least` when a list was `cut`, and those the bots
  follow, the last that moved first.
- `items.refresh {project}`: a round now; answers the sources as they stand after it.

## Not yet

- `mine` on Bitbucket Data Center; Jira's description, and the comments of the work items no
  subscription follows (their `item.commented` is not emitted: no comment field is asked of the
  search); a Jira work item deleted or moved to another project stays as it was last read.

## Tests

On the fake `gh`, `bkt` and `acli` (`crates/flottille/tests/items.rs`), which keep, for a
`--search` with `updated:>=` or a `q` with `updated_on>=`, only what changed at or after it. The
fake `gh` assumes what the real one does with an item that is gone: a transferred issue is no
longer listed and `gh issue view` of its old number answers with its new url; a deleted one is
neither listed nor found ("Could not resolve to"). The
daemon of every other test makes no round of its own (`FLOTTILLE_TEST_NO_FETCH`, which the tests'
harness sets, and which the daemon's log says once), so that the calls their fakes record are their
own.

# Forges

What the forge of each repository of a workspace says of the workspace's branch: its pull request
and the pull request's checks. A repository's branch is the one its worktree is on now, not the
one recorded at creation ([`workspaces.md`](workspaces.md), "The branch"): what is read, opened,
merged and checked follows a `git switch`. The first step of the milestone "Forges and tickets"
(`docs/design.md` §13). **Reading**, and the writes an agent makes with `forge`, each a call to
judge at the gate ([`commands.md`](commands.md)).

GitHub and Bitbucket (Cloud and Data Center) are the forges read. In the code a forge is one member
of `forge::Forge`, read through its own command line (`gh`, `bkt`); others will sit beside them.

## The user's own command line

Flottille talks to a forge through the command line the user installed and signed in to: `gh` for
GitHub, `bkt` for Bitbucket (below). It is spawned without a shell, as `git` is, with the daemon's
environment (the user's), so that the user's own sign-in works; `GH_PROMPT_DISABLED=1` keeps `gh`
from waiting for an answer, and a call is cut after 30 s. Every call names the repository (`-R
github.com/owner/name`, from the repository's declared forge; for `bkt`, `--workspace` or
`--project` and `--repo`): nothing depends on the daemon's working folder. The host is named in
`-R` because `gh` otherwise takes it from `GH_HOST` when the user's environment sets it, which
would send a read or a write to another host than the one the declaration was checked against.

- **Flottille never reads, keeps nor prints a token.** It never runs `gh auth token` nor
  `--show-token`, never reads `gh`'s configuration folder. Of `gh auth status --hostname
  github.com` it reads the exit code, and, when that is not 0, whether the command line says it
  holds no login (below); when it is 0, the account in use (shown masked to its first letter, as
  every account is) and the names of its token's scopes ("Which `gh`, which scopes", below):
  nothing else it prints is kept.
- **What `gh` and `bkt` print is masked** before it is shown or stored (titles, comments, errors),
  as every output is (`flottille_core::secrets`).
- **Agents never get that environment.** An agent's process and its command runs have the forge
  tokens emptied and `GH_CONFIG_DIR` and `BKT_CONFIG_DIR` pointed at an empty folder
  (`docs/tools.md`); an agent reads the forge only through `forge` below, never by running
  `gh` itself, and **never by running `bkt`, reads included** (see "Bitbucket").

## The programs it needs

Each program is checked where the forge is chosen, as the providers' are (`docs/agents.md`): the
project's Settings and `flottille doctor` say, for the forge of each repository and for the tracker,
whether `gh`, `bkt` or `acli` is **found** (on the daemon's PATH, with the version it prints for
`--version`, given 5 s) and whether it is **signed in**, by the checks Flottille already uses and no
other: `gh auth status --hostname github.com`'s exit code, `acli jira auth status`'s exit code, and
for `bkt` a context for the host (never `bkt auth status`, below). A configuration folder is never
read and nothing a program prints of the account is kept.

When the program is missing, the advice is its **official installation page** and, where one command
fits most systems, that command; when it is signed out, the commands that sign in. Flottille installs
nothing and signs nobody in: the window offers a Copy button for each command, and the page opens
with the system's default handler.

| Program | Installation page | Command | Signs in with |
|---|---|---|---|
| `gh` | <https://cli.github.com/> | none (each system has its own) | `gh auth login` |
| `bkt`, Bitbucket Cloud | <https://github.com/avivsinai/bitbucket-cli> | `brew install bitbucket-cli` (macOS and Linux with Homebrew) | `bkt auth login https://bitbucket.org --kind cloud --web`, then `bkt context create bitbucket-org-<workspace> --host api.bitbucket.org --workspace <workspace>` |
| `bkt`, Data Center | the same | the same | `bkt auth login https://<host> --web-token`, then `bkt context create <host>-<project> --host <host> --project <PROJECT>` |
| `acli` | <https://developer.atlassian.com/cloud/acli/guides/install-acli/> | none | `acli jira auth login`; signed in to another site: `acli jira auth switch --site <site>` |

**A check says one of three things** (#1315), for `gh`, `glab`, `acli` and `bkt` alike: **signed in**
(exit 0, or for `bkt` a context for the host), **not signed in** (the command line says it holds no
login: `gh auth status` says `You are not logged into any GitHub hosts`, or its `- Error:` line is a
401, bad credentials or an expired token, `acli` and `glab` that they are not logged in or not
authenticated, a `bkt` listing with no context for the host), and **could not check** (any other
failure: the network, a service that is down, a rate limit, a command that gives no answer in 30 s).
`gh` prints every failure of its API call but a timeout in the shape of a bad token (`X Failed to
log in…`, `- The token in keyring is invalid.`), with the real cause on its `- Error:` line, so for
`gh` that line, not the shape, says which it is. When unsure, a failure that is not a clear "not
logged in" is "could not check": it says nothing of who is signed in, and is never answered with a
sign-in. It carries the command line's `- Error:` line for `gh`, else its first error line (for
`glab`, what its failed call answered), masked, with no login said, or `no answer in N s`; the
daemon's log says the same line (`gh could not be checked: <line>; what is shown could not be
refreshed`). A write that finds the check could not be made says nothing was written instead. What the projects show of a forge or a tracker (pull requests, tickets) keeps its
last known state when a check could not be made, and says it could not be refreshed, rather than
"not signed in".

The `bkt` commands are the ones its README gives (Cloud by the browser, Data Center by a personal
access token), with the workspace or the project of the repository that declares the forge, and the
context named after the host and that workspace or project, its letters and digits and the rest a
hyphen (`git-example-com-proj`), so that the commands can be run as they are. A Cloud context names
`api.bitbucket.org`, the host `bkt`'s API needs: Flottille's own check accepts that name and
`bitbucket.org`, and the advice never gives a command the API would refuse. `acli` keeps one active
site: the check reads the `Site:` line of `acli jira auth status`, as the tickets do
(`docs/tickets.md`), and says when it is signed in to another site than the tracker's, with the
switch command. The programs are checked together, each with its own time (the version 5 s, a
sign-in check 30 s): one that hangs costs its own time, not the sum of them. The state is read when the
Repositories tab of the project's Settings opens, again after a forge or the tracker is saved and each
time the window takes the focus back while the tab is shown, in silence, and whenever the user asks
on the line of a program that is not ready (Check again); never in a loop and never on a timer. See
`project.programs` (`docs/protocol.md`), the window below, and `flottille doctor`
(`docs/cli.md`), which names the programs of the registered projects only, a missing one a warning
and never a failure.

### Which `gh`, which scopes

**The sign-in of a command line is that of the machine and the user that run the daemon** (#1615).
On a server where Flottille runs as a system user of its own (`flottille`, home `/home/flottille`),
`gh` is that user's sign-in, not the one on the user's PC; a session in Full runs the real `gh` of
that machine and that user, no other. So what is said of `gh` always says whose it is, in the same
words wherever it is said (the machine's name among the user's when it has one, else the host's own,
then the user the daemon runs as):

- **A refusal for a scope.** A run that failed and whose output holds GitHub's refusal of a token
  without a scope (`refusing to allow an OAuth App to create or update workflow … without `workflow`
  scope`) is answered with one more line, the output kept as it was: `gh on server (user flottille)
  lacks the workflow scope: run `gh auth refresh -s workflow` there`. Only GitHub's own refusal
  counts, on one line: words alone in a failed run's output (a test that prints them) say nothing,
  and nor does the refusal of a Personal Access Token (one a credential helper gives), which
  `gh auth refresh` does not change.
- **The account and what it lacks.** `flottille doctor` and the Forge row of the project's Settings
  (on the machine shown: the daemon of that machine reads it and says it) show the account `gh` is
  signed in with, and warn when the token lacks a scope Flottille's pushes need: `repo`, and
  `workflow` only for a repository that has `.github/workflows/` and is pushed over HTTPS (over SSH
  there is no token to check; the same line). The line names the host unless it is `github.com`
  (`gh auth refresh -h <host> -s workflow`). A token that lists
  no scopes (a fine-grained one) says nothing is missing: nothing is known of it. Only `gh auth
  status`'s account and scope names are read, never a token.
- **The agent's guide** (the project's map) says on which machine, as which user, its commands run,
  and that a sign-in refused there is that one's: it says which command was refused, there, and
  what it said, rather than guessing (a copy of a login, the vault).

### Signing in from the window

The window's Settings, Agents, list `gh`, `glab`, `acli` and `bkt` under **Forges and trackers**
(those the projects use first), each with its version and whether it is signed in, and start their
own sign-in on the machine shown: `docs/agents.md`, "Signing in", which says each command, what it
shows and what it keeps (nothing but the address and the code, in memory, while it runs). The
checks above are unchanged; `glab`'s is its own `glab auth status --hostname <host>`.

## The forge of a repository

**Each repository declares its forge, and nothing is guessed.** The project's file says it, per
repository (`docs/projects.md`), written by the project's Settings in the window or by hand:

```toml
[[repositories]]
path = "api"
forge = { kind = "github", repository = "acme/api" }
# forge = { kind = "bitbucket-cloud", repository = "acme/api" }
# forge = { kind = "bitbucket-data-center", host = "git.example.com", repository = "PROJ/api" }
```

A repository with no `forge` is never read nor written on a forge: no `gh` nor `bkt` is run for
it, and it is said as `no forge set for this repository: choose it in the project's Settings (the
window), or write its `forge` in the project's file; Flottille never guesses it`, never as an
error. A project registered before forges were declared reads nothing until they are set; its old
`[forges]` table is ignored and said (`… (the project's [forges] table is no longer read)`).

The remote's address (the repository's `remote`, `origin` by default, from `git remote get-url`)
serves two things, and only those:

- **Pre-filling the Settings.** The window proposes, for a repository with no forge, what its
  address says: `github.com` is GitHub `owner/name`, `bitbucket.org` is Bitbucket Cloud
  `workspace/name`, and another host is proposed as Bitbucket Data Center `PROJECT/name` only when
  the address has a Data Center form (`ssh://git@host:7999/PROJECT/name.git`,
  `https://host/scm/PROJECT/name.git`, with a context path before `scm` when the server has one, or
  the `projects/PROJECT/repos/name` page's). Anything else is proposed as no forge. The proposal is
  active only once the user saves.
- **The safety check.** Before anything is read or written, the declared forge must agree with the
  remote: the same host and the same repository path (case aside), for **every** URL of the
  remote, fetch and push (`git remote get-url --all`, and again with `--push`, `insteadOf`
  applied): a `pushurl` or a second `url` that leads elsewhere would send the push there while the
  pull request opens on the declared repository. A repository whose remote leads elsewhere is
  refused with its reason, for example `refused: api is declared on GitHub acme/api, and its
  remote origin: it leads to github.com/other/api, not to GitHub acme/api; nothing was asked of
  the forge: …`; Saving such a forge is refused the same way. A declared forge never silently wins
  over the remote, nor the remote over it. A refusal shows a remote's address without what comes
  before its host (a user, a password, a token) and masked, as every output is, an address
  without a host included.

**An SSH host alias** (`git@gh-work:acme/api.git`, `gh-work` being a `Host` of the user's
`~/.ssh/config`) is resolved the way `ssh` resolves it: when an address reached over SSH has
another host than the declared one, Flottille runs `ssh -G <host>` (spawned without a shell, cut
after 5 s) and reads the `hostname` line of what it prints, nothing else of the SSH
configuration. The declaration is checked against that host; a refusal names both (`… (gh-work
is an SSH alias of gitlab.com)`). When `ssh` is missing or cannot say the host, the alias stays
unresolved and the repository is refused, saying why. A host that is the declared one is never
resolved, and a host that could pass for an option is never given to `ssh`. The window proposes no
forge from an alias: the user chooses it in the Settings, and saving it is checked as above.

A name that could pass for a flag or a path (a leading `-`, anything but letters, digits, `.`, `_`,
`~` and `-`) is no repository, and a host is a name alone (no scheme, port or path).

**`forge` refuses to write for a repository with no forge declared**, naming it (`docs/commands.md`).

## What is read

For each GitHub repository, the pull request of the workspace's branch, the newest when there are
several (`gh pr list -R github.com/owner/name --head <branch> --state all --limit 1`), then the pull request
itself (`gh pr view <n> -R github.com/owner/name --json …`):

- its number, title, state (`open`, `draft`, `merged`, `closed`), base branch and URL;
- its head branch, and whether it is mergeable: `mergeable` says `MERGEABLE` or `CONFLICTING`
  (anything else, `UNKNOWN` while GitHub computes it, is not known yet);
- its review decision (`approved`, `changes requested`, `review required`, or none);
- its checks, each with its name and its state: `passing`, `failing`, `pending` or `skipped`;
  and the checks as one mark: `failing` when one fails, else `pending` when one runs, else
  `passing` (skipped ones count as passing in the mark, but a merge needs one that passed: a pull
  request whose checks were all skipped is refused like one with none); none when there are no
  checks. **Each check counts once, its latest run**: GitHub lists every run of a check on the
  head (a run again, a workflow run superseded or cancelled and started again, the same name
  twice). A check is a job of its workflow (`workflowName` and `name`) or a commit status (its
  `context`), so two workflows with a job of one name, or a status and a run of one name, are
  two checks. Of the runs of a check, the one that started last (`startedAt`, else `createdAt`;
  of two that started together the one listed last) is the check, whatever the others said; a
  run with no start (queued) is placed by the listing alone, the latest when listed after the
  other. A check is `pending` only when that run is queued or runs, and a cancelled run that is
  the latest still fails. `forge` `show`, `forge` `merge` and the items read the checks through
  that one rule; `forge` `rerun` runs again the latest run of each workflow of the
  head (`gh run list … --json …,createdAt`) when it failed, and refuses when none did;
- its comments (their number; `forge` `show` gives their text, and the reviews');
- whose review is asked (`reviewRequests`: a person's login, a team's name), which the rounds of
  the items keep as the item's `details.requested` (on Bitbucket, the reviewers whose verdict is
  pending): a routine waiting for a review asked of the user reads it ("Routines" below);
- with `detail: full`, its **review threads** ("Review threads" below), counted otherwise where
  they were read;
- for a merged or closed one, **the comment it was closed with**, when the forge gives one
  ("The closing comment" below).

### The closing comment

`forge` `show` of a merged, declined or closed pull request says `closing comment (<author>): …`
under its other lines, in the short detail as in the full one, and nothing when the forge gives
none (no empty line). It is the comment the pull request was **closed with** (`gh pr close
--comment`, `bkt pr decline --comment`), not any comment its closer wrote earlier: an "LGTM" from
the day before the merge is not one. No forge calls a pull request's last words a field of its
own, so each gives what it really exposes:

- **GitHub**: `gh pr view --json` has no closing comment, and no closer for a closed pull request
  (`mergedBy` and `mergedAt` are the merger's of a merged one alone, and are read with the rest).
  A merged pull request with them costs no call; otherwise the closer is read from the issue
  events (`gh api repos/{owner}/{name}/issues/{n}/events --paginate --jq …`, documented REST: the
  last `merged` or `closed` event's `actor.login` and `created_at`, one line each for those
  events). The closing comment is the closer's last comment **in the minute before** that
  instant; none when they wrote none then. An app is the same whether `gh` names it `app/stale` or
  the events `stale[bot]`. When the events cannot be read, nothing is said of a closing comment,
  the rest of `show` is as usual, and the daemon's log says it once.
- **Bitbucket Cloud**: the pull request's own page (`bkt api`, already read) says `reason`, the
  text it was declined with, and `closed_by`. The reason is the closing comment, said without an
  author when the page names no `closed_by`. Cloud keeps no comment as the one a pull request was
  closed with and gives no time of the closing, so no comment stands in for the reason; a merge
  message lives in the merge commit, not on the pull request: a merged pull request has none.
- **Bitbucket Data Center**: its activities (already read) hold a `MERGED` or `DECLINED` one with
  the `user` who did it and its `createdDate`; the closing comment is that user's newest comment
  in the minute before it (each `COMMENTED` activity has its `createdDate`). Without those times,
  none. Data Center's decline and merge take no message.

**These shapes (`reason`, `closed_by`, the activities' `user` and `createdDate`, the issue
events) are assumed from the forges' REST documentation, not from `gh`'s or `bkt`'s source, and
the maintainer checks them on a real server.**

**`gh` missing or not signed in** is said once for the workspace, in `problem`, with what to do
(install it, `gh auth login`), and in the daemon's log once when it starts being so. Nothing else
is asked of `gh` then, and the rest of Flottille works as before. The same for `bkt` (below): each
command line's problem is said once, and stops only the repositories it would have read, so that a
workspace with a GitHub repository and a Bitbucket one still shows the one that works.

## When it is read

- **On demand**: `workspace.forge` (and so `flottille workspace show`, the window's project page)
  answers the last state read when it is less than a minute old, else reads it now; `forge` `show`
  always reads now.
- **While a client watches the workspace**: a session page of the window, or `flottille watch
  --forge <project> <workspace>`, asks `workspace.forge` with `watch: true`; from then on, for as
  long as that connection is open, the daemon reads the workspace again about once a minute.
  When a read fails (`gh` missing, not signed in, or a call failing), the next one waits twice as
  long, up to 16 minutes, and back to a minute after a read that works.
- **And continuously, for the whole project**: every pull request of each repository whose forge
  is declared is read by the daemon on its own, incrementally (only what changed since the last
  round), within a budget (a round a minute while a window is connected, every 5 minutes
  otherwise, longer for a forge that fails), kept in the store and said as `item.*` events
  ([`items.md`](items.md)). The workspace's state above is still read on demand and while it is
  watched. A subscription to a pull request reads nothing of its own: it hears the rounds'
  events ("Subscriptions" below), and `forge list` answers from what they stored.

### One read for every reader

GitHub counts what one account asks in an hour, whatever the program and the machine (5,000 for its
REST API and as many for GraphQL, which every `gh pr` and `gh issue` uses). What the daemon reads
of GitHub **on its own** is therefore read once for all who want it: the rounds of the items of
every project, the watched workspaces, the followed runs and the routines share it, whatever their
number, and nothing is read again that did not move:

- **Whether something moved is a conditional request.** `gh api <path> -i` gives the answer's
  `ETag`; the next request carries it (`-H 'If-None-Match: …'`), and GitHub answers `304 Not
  Modified` while nothing changed, **which it does not count**. GraphQL has no such request: it is
  asked once a REST answer changed. The answer is told by its status line, never by what `gh` says:
  given a `--jq`, `gh` runs it on the empty body of a `304` and fails with `unexpected end of JSON
  input`. An answer serves the other readers for 30 s with nothing asked, and those that wait for
  one that fails are given its failure.
- **One request says it for a whole repository**: its 30 pull requests changed last (`repos/<owner>/
  <name>/pulls?state=all&sort=updated&direction=desc&per_page=30`; `…/issues?…` for a tracker). A
  round compares that page with what is stored and reads alone each one that differs: GitHub's
  search, which may list a change minutes late, is not asked. Only when more changed than the page
  says is it, and then again at each round for 5 minutes. A detail still said as it was before the
  change the page says is read again at the next rounds, three at most. A watched workspace finds in the page
  whether its branch's pull request changed or a newer one was opened.
- **One `gh pr view` a pull request**, whoever wants it, when it changed, or when its checks did
  (they move without it): `repos/…/commits/<head>/check-runs` and `…/status` say it, asked for an
  open one. An open pull request that does not move is read whole again every 15 minutes, and at
  each read while GitHub has not computed whether it merges. With more than 100 check runs, they
  are read with the pull request while one runs, as before.
- **A followed run** that goes on is one conditional request of its state (`…/actions/runs/<run>`),
  shared by the agents that follow it; its jobs are read once it ended.
- **The sign-in** (`gh auth status`, a request too) is checked again for these reads after 10
  minutes, or once a call failed.
- A conditional request GitHub refuses (403, 404, 422) is not made again for 10 minutes, and the
  read it would have saved is made as before.

GitHub's events are not read in their place: a repository's events come from 30 s to 6 h late, by
its documentation, and say nothing of the checks; a webhook needs an address GitHub can reach.

**How late the window is**, then: what happens to a pull request (a push, a comment, a review, its
checks) shows within about a minute while a window is connected; without one, a watched workspace
(`flottille watch --forge`) is as quick, and what the rounds alone read within about 5 minutes. A
conflict its **base** made shows within 15 minutes: it changes nothing GitHub says of the pull
request. A merge reads the pull request at once, whatever is shown.

What an **agent's tool** reads, and `items.refresh`, is read now, as said above: only the daemon's
own reads are shared. A write through Flottille makes what is kept be asked again at once.

### GitHub's limit

- **Counted.** Each call of `gh` is counted by who asked (`pull requests`, `tickets`,
  `workspaces`, `followed runs`, `routines`, `tools`, `other`), with those GitHub did not count.
  `flottille status` says it (`docs/cli.md`), and `daemon.status` as `github`. A call of `gh` may be
  more than one request (a long list, a run with its jobs).
- **What is left** is read from the head of the answers to the conditional requests
  (`X-RateLimit-Remaining`): GitHub was seen to keep more than one count of its REST API for one
  account, of which `gh api rate_limit` says one alone. That command, which is free, says GraphQL's,
  every 5 minutes at most and with the daemon's own reads only (a `gh pr` command shows no header
  of its answers). The smallest share is what counts.
- **Near it**, the free requests keep their rhythm; only what GitHub counts is spared. Under a
  quarter left, a pull request that moves is read again by the daemon 4 minutes at least after the
  last time. Under a twentieth, its reads that count wait for the reset, and the rest is for the
  agents and the user, whose own reads are made. Nothing that waits is lost: it still differs from
  what is stored at the next round.
- **Reached**, nothing more is asked of GitHub before the reset, by anyone: a call of `forge` or
  `tickets` that needs it is answered at once, without asking, `GitHub's limit is reached until
  22:40: forge reads wait until then, and nothing more is asked of GitHub; try again after it`.
- **What waits is said, never silent**: one notification (`forge.limited`; `GitHub's limit is reached
  until 22:40`, or `GitHub's limit is nearly reached: some reads wait until 22:40` once a read does),
  the same in `flottille status` and as the `problem` of each source that waits; it is no failure of
  theirs, and what was read last stays shown. The notification is one row: it says the new time when
  a longer limit takes over, it is shown again, unread, when one comes back within the hour, and it is
  over (`forge.limit_over`) only once nothing waits.
- **How long**: `Retry-After` when the refusal says it (GitHub's "secondary" limit, on what comes
  too fast), else the reset of the count that is out. A refusal that says neither, as a `gh pr`
  command's of the secondary limit, whose header it does not show, is waited a minute, then twice as
  long each time it comes back within half an hour, 16 at most.
- **By account**: a sign-in as another account (from the window, or by hand once the settings'
  programs are checked again) starts clean, of the limit and of what was kept.

Each machine asks and waits on its own account of the limit; two machines signed in as one account
share it, and each reads what is left. Bitbucket's reads are not concerned.

The state is kept in the daemon's memory, not in the store. When a read finds it different from the
last one (its time aside), the daemon emits `workspace.forge` with the whole state
(`docs/events.md`); a workspace with no forge to read says nothing.

## How fast `forge show` is read

A pull request is several reads of its forge, and on Bitbucket each is a round trip through `bkt`
(10 to 14 s were measured for one Cloud pull request, read one call after the other). Two things
make `forge show` fast, neither of which changes what is read or how a failure is said:

- **What does not depend on another read runs together.** Once the pull request is found, its
  checks, its conflicts, its page and its comments (Data Center: its activities) are read at the
  same time, then the logs of its failed checks, how long its CI takes and its closing comment
  are. The logs of the failed checks are read together as well, and the bounds of "Why a check
  failed" are applied in the checks' order, as they are when the logs come one by one. A read
  that fails fails alone: the best-effort ones (conflicts, CI, closing comment, a log) are still
  left out, and the failure said is still the first of the checks, the page and the comments.
  What is asked of the user's `gh` or `bkt` first (that it is there, and signed in) still is:
  nothing else is asked of a program that is not.
- **What was read is given again for 30 s.** The daemon keeps the last pull request `forge show`
  read, by its forge and its number, and the next `forge show` of it (with or without `number`:
  the one without keeps what it read too) is answered from it without a call, saying so (`(as read
  12 s ago; "fresh": true reads it again)`). `fresh: true`, `detail: full` and `forge checks` read
  it again and keep what they read. A read that fails is never kept. Any write through Flottille (`forge create`,
  `comment`, `edit`, `merge`, `rerun`, `close`, `reopen`, a pipeline's `run`, `stop` or `step`)
  drops everything kept, and a read that began before the write does not put back what it read.
  Time is the daemon's clock (`FLOTTILLE_TEST_CLOCK`, as everywhere).

The window's session link does not read a pull request by its number: it asks `workspace.forge`,
which reads the workspace's branch, answers from its own state of up to a minute
("When it is read" above), and is made of no logs nor CI times. It does not share this cache; the
tickets it shows are shared ([`tickets.md`](tickets.md), "How fast it is read").

The developer log ([`developer.md`](developer.md)) records, for each `forge` and `tickets` call,
`reads`: how many command lines ran (`ran`), the sum of their durations (`total_ms`), the slowest
(`slowest_ms`) and whether the cache answered (`cached`). A call whose `duration_ms` is near
`slowest_ms` and far under `total_ms` ran its reads together.

## The protocol and the command line

- `workspace.forge {project, name, watch?}` answers the workspace's forge state
  (`docs/protocol.md`).
- `flottille workspace show <project> <name>` ends with each repository's pull request and its
  checks, and `--json` holds the state under `forge` (`docs/cli.md`).
- `flottille watch --forge <project> <workspace>` watches the workspace while it prints the events.

## The window

The session page's `WORKSPACE` section shows, under each repository, its pull request: its number
and state, and its checks as one mark drawn by shape as well as colour (`✓` passing, `✗` failing,
`●` pending). The project page's place card shows the same for its workspace. A click opens the
pull request with the system's default handler. The session page watches its workspace while it is
open.

The project's Settings (Repositories tab) say, in each repository's Forge value, the state of the
program it needs (`GitHub · gh ✓`, its version and the host it is signed in to in the tooltip), and
when it is not ready, a line saying what is missing (`bkt not found` with the installation page
and its command, or `gh is not signed in to github.com` with the sign-in command) and a quiet Check
again on that line only; the Tracker the same for `acli` or `gh`. The tab reads them anew when it
opens, after a change of forge or tracker, and each time the window takes the focus back while it
is shown (`design.md` §10). Each line unfolds and fades in as it comes and folds away as it goes. When the state itself
changes (not found, signed out, signed in to another site, ready), the old line folds away and
fades out while the new one unfolds and fades in, and the ink moves from red to green with them. A
read that fails leaves what was known and says nothing, unless the user asked (Check again): then it
is a toast, and Check again stays there to ask again.

## Bitbucket

Read and written through the user's own `bkt`
(<https://github.com/avivsinai/bitbucket-cli>, Go), the same way, and shown the same way (CLI,
window, `forge`): a pull request has its number, title, state, base, link, review, checks and
comments, as above, its head branch and whether it is mergeable, and, for Bitbucket, its reviewers (`reviewers`: each name with `approved`,
`changes requested` or `pending`), which GitHub's reviews say otherwise.

**The release read is v0.9.0**, commit `f70c9c50e4496f1fa2ae40ced62061eeb905a00a`. What follows is
what its source says; a newer release may print otherwise, which the maintainer checks on a real
server (nothing here calls Bitbucket). Files are the repository's, lines those of that commit.

| What Flottille runs | What it reads of the answer | Source |
|---|---|---|
| `bkt context list --json` | `contexts[].name`, `.host`, `.active` (no secret in it) | `pkg/cmd/context/context.go:169-262` |
| `bkt pr list --context C --workspace W --repo R --state all --limit 50 --json` (Cloud), `--project P` instead of `--workspace` (Data Center) | `pull_requests[]`: Cloud `id`, `title`, `state`, `source.branch.name`, `source.commit.hash`, `source.repository.full_name`, `destination.branch.name`, `destination.repository.full_name`, `links.html.href`; Data Center `id`, `title`, `state`, `fromRef.displayId`, `fromRef.latestCommit`, `fromRef.repository.slug` and `.project.key`, `toRef` the same, `participants[]` (`user`, `role`, `status`, `approved`), `links.self[0].href` | `pkg/cmd/pr/pr.go:78-91` (flags), `:153` and `:218` (`pull_requests`); `pkg/bbcloud/pullrequests.go:14-60` (shape, `source.commit.hash` at `:41-43`), `:87` (`state=all` is no filter); `pkg/bbdc/client.go:96-122` and `pkg/bbdc/pullrequests.go:17-22` (shape, `Ref.LatestCommit` at `client.go:117-123`), `pkg/bbdc/client.go:265-267` (`state` as given, uppercased) |
| `bkt pr checks <id> --context C … --json` | `statuses[]`: `state`, `name`, `key` | `pkg/cmd/pr/pr.go:1754-1809` (flags), `:1998` (`statuses`), `:2198` (the states); `pkg/types/commit_status.go:5-11` |
| `bkt api <path> --context C [--param k=v]` (GET) | the server's own JSON, unchanged | `pkg/cmd/api/api.go:23-48`, `:138-140` |
| `bkt pr create --context C … --source <branch> --target <base> --title T --description D [--reviewer N]…` | `✓ Created pull request #<id>` | `pkg/cmd/pr/pr.go:597-615`, `:664`, `:696`; `--reviewer` at `:614`, sent as `{"username": N}` on Cloud (`pkg/bbcloud/pullrequests.go:232-237`) and `{"user": {"name": N}}` on Data Center (`pkg/bbdc/pullrequests.go:75-82`) |
| `bkt pr merge <id> --context C … --strategy S --close-source=false [--message M]` | the exit code | `pkg/cmd/pr/pr.go:1314-1334` (`--message`, the merge commit's message, `:1332`, given to both servers, `:1372-1376` and Cloud's `MergePullRequest`); `pkg/bbcloud/pullrequests.go:351-388` (Cloud takes `merge_commit`, `squash` and `fast_forward` only, `:352-356`, `:363-365`); `pkg/bbdc/pullrequests.go:108-132` (`mergeStrategyId`, given as it is) |
| `bkt api /repositories/W/R/pipelines/ --context C --param pagelen=50 --param sort=-created_on` (GET; the sort is a `--param`, not a `?` in the path: `bkt api` is not known to merge one into the other) | `values[]`: `build_number`, `state.result.name`, `target.type`, then `target.ref_name` (a branch's pipeline) or `target.source` and `target.destination` (a pull request's: `pipeline_pullrequest_target`), `target.selector.type`, `target.selector.pattern` | Atlassian's REST documentation (Pipelines, list pipelines). Not `bkt pipeline list`: it decodes `target.ref.name` (`pkg/bbcloud/client.go:140-152`) while the API sends `ref_name`, so every branch it prints is empty (seen live with v0.37.0), and a pull request's pipeline has no `ref` at all |
| `bkt pipeline list --context C --workspace W --repo R --limit 50 --json`, for the CI durations only ("How long CI takes") | `pipelines[]`: `state.result.name`, `created_on`, `completed_on` (`pkg/bbcloud/client.go:139-152`; the list has no duration field; its `target.ref.name` is empty, which the durations do not need) | `pkg/cmd/pipeline/pipeline.go:177-210`; `pkg/bbcloud/client.go:100-120`, `:145` (newest first: `sort=-created_on`) |
| `bkt pipeline run --context C --workspace W --repo R --ref <branch> [--selector-type pull-requests --selector-pattern <p>]` | the exit code | `pkg/cmd/pipeline/pipeline.go:81-133` (v0.37.0; the selector flags at `:127-128`), `pkg/bbcloud/client.go:431-482` (`ref_type: branch`, `ref_name`, `selector`) |
| `bkt pipeline view <build> --context C --workspace W --repo R --json` | `steps[]`: `uuid`, `name`, `state.name`, `state.result.name`; for a followed run `pipeline.state` and its times ("Following a run"). Its `pipeline` holds no branch, commit, selector nor who stopped it (`:139-152` decodes `target.type` and an always empty `target.ref.name`): those are read from `bkt api /repositories/W/R/pipelines/{uuid}` | `pkg/cmd/pipeline/pipeline.go:416-480` (v0.37.0; `{pipeline, steps}`), `pkg/bbcloud/client.go:559-604` (`PipelineStep`) |
| `bkt pipeline logs <build> --context C --workspace W --repo R --step <uuid>` | the step's log, as text | `pkg/cmd/pipeline/pipeline.go:679-726` (v0.37.0), `pkg/bbcloud/client.go:692-725` (Cloud only) |
| `bkt pipeline run … --ref <branch> [--selector-type custom --selector-pattern <name>]`, for `forge` `run` with no variable ("The CI family") | the exit code, and a run's number `#N` when it prints one | `bkt pipeline run --help` of v0.37.0 (`--selector-type`, `--selector-pattern`, `--var`) |
| `bkt api /repositories/W/R/pipelines/ --context C --method POST --input <json>`, for `forge` `run` with variables | the new pipeline's `build_number` | Atlassian's REST documentation (Pipelines, run a pipeline: `target` a `pipeline_ref_target` with `ref_type`, `ref_name`, `selector.type` and `.pattern`; `variables[]` with `key`, `value`, `secured`); `bkt api --help` of v0.37.0 (`--method`, `--input`) |
| `bkt api /repositories/W/R/pipelines/{uuid}/stopPipeline --context C --method POST`, for `forge` `stop` | the exit code | Atlassian's REST documentation (Pipelines, stop a pipeline); the uuid is `pipeline.uuid` of `bkt pipeline view --json`, **assumed** |

### What is chosen, and why

- **The host comes from a context.** `bkt` has no `-R`: it takes its host from `--context` or else
  from the context the user left active (`pkg/cmdutil/context.go:22-58`), and takes the
  workspace or project and repository from `--workspace`/`--project`/`--repo` first
  (`pkg/cmd/pr/pr.go:110-111`, `:175-176`). Flottille lists the contexts once per read, picks the active one
  when it is on the repository's host, else the first that is, and always names it, so that the
  user's active context never decides which server is asked. A Data Center context's host key
  carries the port (`pkg/cmdutil/url.go:33-42`): it is compared by host name. `bkt` also reads the
  working folder's remote to fill what is missing (`pkg/cmdutil/context.go:191-215`): every call
  here names all of it.
- **Signed in is "a context for the host exists".** `bkt auth status` is not asked: it ends with 0
  whether or not a host is configured, and checks no token (`pkg/cmd/auth/auth.go:314-410`, its
  token source is a label, `:620`). Whether the token itself is there is known at the first call,
  which then fails with `bkt`'s own sentence (`credentials for host … not found; run bkt auth
  login`), shown as that repository's error, masked. With no context for the host the problem
  says what to do: `bkt auth login https://<host>`, then `bkt context create <name> --host
  <host>`. Flottille reads no token, never runs `bkt auth`, and never prints `bkt`'s
  configuration.
- **A page is 50 at most.** Bitbucket Cloud answers `400 Bad Request: Invalid pagelen` to a
  `pagelen` above the maximum of an endpoint, and its pull request list takes 50 (seen with `bkt`
  v0.37.0, which passes `--limit` as `pagelen`, follows `next` only up to that limit, and so can
  read no more than one page of 50). Atlassian's REST documentation gives 100 as the global
  maximum, says "some APIs" differ, and names none for the comments and the diffstat
  (<https://developer.atlassian.com/cloud/bitbucket/rest/intro/#pagination>): every page Flottille
  asks of Bitbucket is 50, and where it needs more it follows the `next` link of Cloud (to
  `api.bitbucket.org` only) or the `nextPageStart` of Data Center, up to the totals below. The
  fake `bkt` of the tests refuses a Cloud `pagelen` above 50 as Bitbucket does.
- **There is no branch filter.** `bkt pr list` filters by state alone, so the 50 newest pull
  requests are listed (`--state all`) and the workspace's branch is picked among them, the
  highest id when there are several. A branch whose pull request is older than the fifty newest
  of its repository is shown as having none, `forge list` says its list may be cut (`Only the
  newest 50 pull requests are read…`), and `forge show` of a number they do not hold says the
  pull request may be older instead of saying it does not exist.
- **The head commit is the source commit.** `source.commit.hash` (Cloud, which may say it cut short:
  Atlassian's own examples show twelve characters, so the shape is assumed) and `fromRef.latestCommit` (Data Center) are read from the list, and
  kept only as a hex hash of at least 7 characters, as GitHub's `headRefOid` is: it is given to
  git as a revision. A removed workspace's squash-merged branch, whose remote branch the forge
  deleted and a fetch pruned, is then covered by its merged pull request (`docs/workspaces.md`).
  Without that field, or with anything else, the removal refuses as it does with no forge.
- **Reviewers and comments are not in what `bkt` models.** Its pull request structs hold no
  comment and, on Cloud, no participant. They are read with `bkt api`, which passes the server's
  answer through, from Atlassian's REST documentation: Cloud
  `/repositories/{workspace}/{repo}/pullrequests/{id}` (`participants[]`: `role`, `approved`,
  `state`, `user.display_name`) and its `/comments?pagelen=50` (`values[]`: `content.raw`,
  `user.display_name`, `deleted`); Data Center
  `/rest/api/1.0/projects/{key}/repos/{repo}/pull-requests/{id}/activities?limit=50`
  (`values[]` whose `action` is `COMMENTED`: `comment.text`, `comment.author.displayName`,
  replies in `comment.comments`). **These shapes are assumed, and the maintainer checks them**:
  nothing in `bkt`'s source prints them. Only the first 100 comments (Data Center: activities) are read, two pages of 50.
- **Mergeable is read the same way, assumed too**: on Cloud, the pull request has a conflict when
  a file of its `/diffstat?pagelen=50` (`values[].status`) is `merge conflict`, and when its
  first 500 files (ten pages of 50) have a `next` still and no conflict, it is not known; on Data
  Center, when its `/rest/api/1.0/projects/{key}/repos/{repo}/pull-requests/{id}/merge` says
  `conflicted`. When that read fails, it is not known, and the rest of the pull request is shown.
- **The review is the reviewers' verdicts as one**: `changes requested` when one reviewer asks
  for it (Cloud `state: changes_requested`, Data Center `status: NEEDS_WORK`), else `review
  required` while one has not decided, else `approved`; none when nobody was asked. It is not
  Bitbucket's merge check.
- **A check is a commit status of the pull request's source commit**, which is where Pipelines
  and the other build tools report: `SUCCESSFUL` is `passing`, `STOPPED` is `stopped`, `FAILED`
  and the like are `failing`, anything else (`INPROGRESS`) is `pending`. A stop is neither a
  failure nor a check that runs, and the mark of the checks as one is `failing`, else `pending`,
  else `stopped`, else `passing`. Pipelines are on Cloud only (`pkg/cmd/pipeline/pipeline.go:20-27`).
- **Which statuses count (Cloud).** A Pipelines build leaves its statuses on the commit, and
  a rerun leaves new ones beside the earlier build's, so the statuses are told apart by the pipeline
  each links to (`…/pipelines/results/<build>`, found among the newest 50 pipelines of the API):
  only the **latest build of each pipeline** counts. **Every pipeline that ran on the head
  counts**, a branch's own push included, as Bitbucket's own merge check counts every status of the
  source commit: a failed branch pipeline fails the pull request's checks. A pipeline is told
  apart by its target (`pipeline_pullrequest_target`, or a branch, a tag, a custom one with its
  `ref_name`), its `selector.type` and `selector.pattern`, and, for a pull request's, its
  `destination`: one branch can be the source of two pull requests, and a passing build for one
  does not hide a failed build for the other. A status no pipeline of the list explains (another
  CI's, an older build) is kept, and of several such statuses of one key (another CI's runs of
  one check; two jobs that show one name have two keys, so they are two checks), the latest made
  (`created_on`, Data Center `dateAdded`) counts alone, as on GitHub. When the pipelines cannot
  be read, the statuses are shown as `bkt` gives them. **Known limits**: only the newest 50
  pipelines are read (no second page), so a status of an older build is kept as it is; and a
  "re-run failed steps" in Bitbucket's page keeps the build number, so the statuses of the build
  are all that are read. Both fail safe.
- **A status is checked against its pipeline (Cloud).** Bitbucket leaves the status of a stopped
  build at `INPROGRESS`, which would be `pending` for ever. A status that still says it runs
  takes the word of its pipeline when that ended (`state.name` `COMPLETED`: its
  `state.result.name`, `SUCCESSFUL`, `FAILED`, `ERROR` or `STOPPED`) or stopped (`IN_PROGRESS`
  with `state.stage.name` `STOPPING`: `STOPPED`); a status that already says how it
  ended is kept. A `PAUSED` stage (a manual step waits) and a `HALTED` one are not a stop and stay
  `pending`: Bitbucket's API says a halted pipeline can be resumed (the scope `pipeline:write`
  "resumes halted pipelines"; its pipeline `status` filter lists `HALTED` beside `PAUSED`).
  **Assumed**: a `STOPPING` pipeline ends `STOPPED`; the stage is not in Bitbucket's published API
  schema (its stages are `RUNNING` and `PAUSED`). A build with a failed step is never put aside as
  stopped, whatever its pipeline says.
  **A stop is not a verdict**: a stopped build does not take the place of the latest build of its
  pipeline on the head while another build of it has statuses there, so a green #603 stands when
  #606 of the same pipeline was stopped, and a failed one stands too. A stopped build that is the
  only one says `stopped`, and the merge is refused saying `its checks were stopped (…): run them
  again with forge rerun`. Bitbucket Data Center has no pipelines: its statuses are read as `bkt`
  gives them, a `STOPPED` one being `stopped`. **Open**: whether Bitbucket's own merge checks
  count a `STOPPED` status against the merge is not known without a real Bitbucket; Flottille
  refuses on it either way, which tells the agent to run the pipeline again.
- **Flottille's own rerun is a branch run.** `bkt` has no way to start a pull request's pipeline:
  `forge` `rerun` runs the branch with `--selector-type pull-requests`, which Bitbucket records as
  a branch run (`pipeline_ref_target`) of the pull requests' definition. It has no `BITBUCKET_PR_*`
  variable and no merge with the destination, so it does not test what a real pull request
  pipeline tests. It is kept as the replacement of the pull request's failed run (it replaces the
  run of the one pull request pipeline of its pattern); with two pull requests from the branch it
  is not known which it was for, so it replaces neither and the failed run still counts.
- **Checks that have not started.** A Cloud pull request whose head has no status, changed
  less than 10 minutes ago (its `updated_on`, which a push moves) and in a repository whose newest
  pipelines are not empty, says `checks: not started yet for <short sha>` (`forge` `show`, and
  `not_started` in the JSON read, `checks not started` in the workspace summary) instead of `none
  ran on this pull request`; later, or in a repository with no pipeline, it is `none ran`. A merge
  is refused either way, there being no check, and says `its checks have not started yet for <short
  sha>` in the first case.
- **Draft is not read.** A pull request is `open`, `merged` (`MERGED`) or `closed`
  (`DECLINED`, `SUPERSEDED`); `bkt pr list` has no draft field, so none is shown. `forge` `edit`
  does set it (`bkt pr publish [--undo]`, below), and `create` still refuses `draft: true` for
  Bitbucket (`bkt pr create --draft` exists, not used yet).

### `forge`'s writes on Bitbucket

The three actions of [`commands.md`](commands.md), under the same classes and the same checks
(the remote leads where the forge is declared; the repository is one of the workspace's; the
pull request is the workspace's own branch's, from the repository itself, into the base the
repository started from: its rule's, or the `base` the workspace was made with,
`docs/workspaces.md`, "The base of each branch"):

- **Every text sent is Bitbucket's Markdown** (#1908): a description, a comment, a review's and
  a reply's text, a closing comment. Bitbucket glues a list into the paragraph line before it,
  where GitHub does not, so a blank line is inserted before a list item that may interrupt a
  paragraph (`-`, `*`, `+` or `1.` with text) or an opening fence that follows a paragraph line,
  never inside a fenced block or an inline code span; nothing else changes, a text normalized
  twice is unchanged, and GitHub's text is sent as written. The `forge` guide says, in `body`'s
  sentence, that the text is adapted to the forge's Markdown; nothing else shows the change.
- `create`: `bkt pr create … --source <branch> --target <base>`, a `--reviewer` for each of
  the project's reviewers; it prints no link, so the pull request is read back by its number for
  the answer. A reviewer is the name Bitbucket knows them by (Cloud: `bkt` sends `{"uuid": …}` for a
  `{uuid}`, `{"account_id": …}` for an account id of the shape `<number>:<uuid>`, else the
  deprecated `{"username": …}`, `pkg/bbcloud/pullrequests.go` `reviewerIdentity` at v0.37.0, and
  `pr edit --remove-reviewer` matches a `{uuid}`, a username or an account id,
  `matchesCloudUser`; Data Center: the user's `name`, the login). What the agent names is
  found first (#795, "People" below), and Flottille sends a Cloud person's `{uuid}`.
- `merge`: the open pull request of the branch, not from a fork (Cloud: source and
  destination repositories are the same; Data Center: the same slug and project key), into the
  base: `bkt pr merge <id> --strategy S --close-source=false`, `S` the method's strategy: `squash`
  is `squash` on both; `merge` is `merge_commit` on Cloud and `no-ff` on Data Center; `rebase` is
  `rebase-ff-only` on Data Center (rebased onto the base, no merge commit, as GitHub's), and is
  refused on Cloud before anything is asked, since `bkt` takes no rebase strategy there.
  `--close-source=false` because `bkt` closes the source branch by default
  (`pkg/cmd/pr/pr.go:1334`) and `gh pr merge` does not. A squash `message` is given whole with
  `--message M` (subject and body in one text, as Bitbucket takes it); left out, the server writes
  its own. Not yet seen on a real server: that Cloud and Data Center keep it as the squashed
  commit's message. When the server refuses the merge, the
  answer says first what `bkt pr merge` said (its message, masked, up to 600 characters), then
  Flottille's reading of it: the strategies the repository allows are read (Cloud:
  `destination.branch.merge_strategies` of the pull request's own page; Data Center: the `enabled`
  ones of `mergeConfig.strategies[].id` in `/rest/api/1.0/projects/{key}/repos/{repo}/settings/pull-requests`,
  both through `bkt api`, **assumed shapes**) and, when the method is not among them, the reading
  names the methods they allow, then the strategies it allows that no method reaches (`ff`,
  `squash-ff-only`, `fast_forward`…) as it names them; when the method is among them, the server's
  own refusal is the result. **A list that is absent, empty or unreadable is "unknown", never "none
  allowed"**: the answer gives the server's refusal alone and says that which methods the
  repository allows could not be read. "None of squash, merge and rebase" is said only when the
  list is present and holds strategies that no method reaches. **After any error of `bkt pr
  merge`, and when it does not answer within the time of the forge's calls (30 s: `the merge did not
  answer within N s`), the pull request's page is read back before anything else is said**: when it
  says `merged`, the answer is that it was merged when Bitbucket had taken this merge, else that it is
  merged and nothing more ("A write cut off"). Bitbucket Cloud merges in the background (`202
  Accepted` and a task), which `bkt` may not read (`cannot unmarshal string into Go value of type
  bbcloud.mergeTaskStatus`, v0.37.0), may stop following (`may still be running`, `completion is
  unknown`) or says is queued with exit code 0 (`Merge queued for pull request #N`, v0.43.1). After
  one of these, or no answer in time, a page still `open` is **a merge that goes on**: the answer says
  the pull request `is merging`, not merged yet, and Flottille reads its page every 5 s for 5 min
  at most, then tells the agent by a delivery how it ended: merged, declined, or still open at the
  end of the bound, so not merged. The following is the daemon's own memory: a daemon stopped
  meanwhile tells nothing, and `forge show` says the state. A read back that fails right after such
  a merge says so, claiming neither. Any other error with a page not merged is the server's
  refusal, said as above. Before the merge, as for GitHub, it is refused
  when no check ran on the pull request (`bkt pr checks` lists none, or answers `"statuses": null`
  for a commit with no status; an answer without `statuses` is not that: the checks could not be
  read, and nothing is merged), while a check of the pull
  request fails, runs or was stopped, or while the review is `changes requested`
  (Data Center: a reviewer's `NEEDS_WORK` in the list; Cloud: a participant's `changes_requested`
  on the pull request's own page, read with `bkt api`), unless the user waives it.
- `rerun`: **Cloud only**; `bkt` has no re-run of one pipeline, only `pipeline run`, which starts
  one again. The newest 50 pipelines of the repository are read from the API (`sort=-created_on`,
  see the table), and the branch's are the ones whose `target.ref_name` is the branch (pushed) or
  whose `target.source` is (a pull request's). It is done when the newest of them (the highest
  `build_number`) ended `FAILED`, `ERROR` or `STOPPED`; otherwise it is refused. A branch's pipeline is run
  again with `--ref <branch>`; a pull request's with `--ref <branch> --selector-type pull-requests
  --selector-pattern <its target.selector.pattern>` (`**` when it says none). **Assumed, and the
  maintainer checks it**: that Bitbucket runs the pull request's pipeline for a branch trigger
  with that selector. A branch whose pipelines are older than the 50 newest of the repository is
  refused as having none. A Data Center repository is refused: it has no pipelines for `bkt`.
- `comment` and `edit` of a pull request by its number: `bkt pr comment <id> --text <body>` and
  `bkt pr edit <id> [--title T] [--description D]` (`pkg/cmd/pr/pr.go:1654-1669` and `:719-762`,
  which print `✓ Commented on pull request #<id>` and `✓ Updated pull request #<id>`); `bkt pr
  edit` refuses a call with neither, and Flottille refuses it before. An empty `--description` is
  one that is given (`cmd.Flags().Changed`, `pr.go:1695-1757` of v0.37.0): the description is
  emptied, on Cloud and on Data Center.
- `edit` goes further than a title and a description (v0.37.0 help, #360): `--reviewer R` and
  `--remove-reviewer R` of `bkt pr edit`, `bkt pr publish <id>` (alias `ready`) for `draft:
  false` and `bkt pr publish <id> --undo` for `draft: true`, and, for `base`, Cloud's API: `bkt api
  /repositories/<w>/<r>/pullrequests/<id> --method PUT --input
  '{"destination":{"branch":{"name":"<base>"}}}'` once `/repositories/<w>/<r>/refs/branches/<base>`
  answered (a 404 is `refused: <repo> has no branch <base> on the forge; nothing was written`).
  **Assumed, and the maintainer checks them**: that body for the destination (it holds only
  `destination`: check that the pull request's title and **reviewers are still there after the
  move**, Atlassian's "update a pull request" being a `PUT` of the whole pull request, and a `PUT`
  without `title` or `reviewers` having been refused or having dropped them), and that `bkt pr
  publish` and `bkt pr edit --reviewer` behave on his Cloud and Data Center as their help says.
  When a later step fails, the answer names the earlier one that had already changed the pull
  request.
  Data Center is refused for `base` (the `toRef` and the version it needs are not something `bkt`
  helps with), and Bitbucket has no labels on pull requests: `labels` on `create` and
  `labels_add`/`labels_remove` on `edit` are refused naming that, before anything is asked of `bkt`.
- `create` adds the call's `reviewers` after the project's, and `delete_branch_on_merge` is `bkt pr
  create --close-source` (refused before anything is opened for a branch the workspace resumed or
  another workspace is on: the forge's own close of the source branch would delete it). `create` still refuses `draft` on Bitbucket (`bkt pr create --draft`
  exists, and is not used yet). At `merge`, `--close-source=true` replaces `=false` when the branch
  is to be deleted (`docs/tools.md`, "The forge"), since `bkt` sends the flag with every merge and
  its default would override the pull request's own.
- `close` of a pull request by its number: `bkt pr decline <id> [--comment T] [--delete-source]`
  (v0.37.0, `pkg/cmd/pr/pr.go`, `newDeclineCmd`; alias `close`; it prints `Declined pull request
  #<id>`). `--delete-source` is Data Center's only: on Cloud `bkt` ends with `--delete-source is
  not supported for Bitbucket Cloud`, so Flottille refuses `delete_branch` there before declining.
  Its state is read first (`bkt pr list --state all`): only an open pull request is declined.
  `reopen` is refused without a call: Bitbucket cannot reopen a declined pull request, and `bkt`
  has no command for it.
- `list`: `bkt pr list --state OPEN | MERGED | DECLINED | all` (`closed` is `DECLINED`), the
  newest 50, the branch picked from them; `show` with a number finds it among them.

### People

`forge people` and the finding of a reviewer by name (#795, `docs/tools.md`, "People") read, with
the user's own sign-in and no write, what `bkt` and `gh` can list of a repository's people. **No
`bkt` command lists them** (v0.37.0 has `repo default-reviewers list`, which is the repository's
effective default reviewers alone, and no user search), so they are read with `bkt api`, which
passes the server's answer through. **These shapes are assumed from Atlassian's REST documentation,
and the maintainer checks them**:

| What | Path (`--context C`, `--param pagelen=50`/`limit=50`) | Read |
|---|---|---|
| Cloud workspace members | `/workspaces/{workspace}/members` | `values[].user`: `display_name`, `nickname`, `uuid`, `account_id` |
| Cloud default reviewers | `/repositories/{w}/{r}/default-reviewers` | `values[]` as a user |
| Cloud effective default reviewers | `/repositories/{w}/{r}/effective-default-reviewers` | `values[].user` (`bkt` reads it so: `GetEffectiveDefaultReviewers`) |
| Data Center, administrators | `/rest/api/1.0/projects/{k}/repos/{r}/permissions/users` | `values[].user`: `name`, `slug`, `displayName`, `emailAddress` |
| Data Center, else | `/rest/api/1.0/users?permission.1=REPO_READ&permission.1.projectKey={k}&permission.1.repositorySlug={r}` | `values[]`: the same user fields; slower on a large instance (BSERV-13303) |
| Seen on pull requests | `bkt pr list --state all --limit 50 --json` | Cloud `author`; Data Center `author`, `reviewers[]` and `participants[]`, each `.user` |
| GitHub | `gh api repos/{o}/{r}/assignees` and `…/collaborators` `-F per_page=100 -F page=N --jq '.[].login'`, up to 5 pages; `gh pr list --state all --limit 100 --json author,reviews,reviewRequests,assignees` | logins; `login` and `name` of the people on the pull requests |

The Data Center users filter is the one Atlassian's REST reference gives for `GET
/rest/api/latest/users` (its OpenAPI description, Bitbucket Data Center 9.0): a repository
permission filter is the numbered root `permission.N` (`N` from 1) with `permission.N.projectKey`
and `permission.N.repositorySlug` (its example: `permission.2=REPO_ADMIN&permission.2.projectKey=
TEST_PROJECT&permission.2.repositorySlug=test_repo`); `filter` is the text a name, e-mail or login
contains. The path and its parameters are the documented ones, **still unverified on a real
server**.

**Whether a list is the whole of the people.** A part of a name (a word of a display name) is only
trusted when no one else with those words can be missing, so a listing says whether it is
*complete*: the forge's own lists were all read, none was cut (Bitbucket's 200, GitHub's 5 pages of
a hundred; a collection that holds more, or a GitHub page that is full on the last page read, is
cut), and none failed. Data Center's `permissions/users` holds **the direct grants only** (a group's
members, the project's and the instance's are not in it), so it is never complete; the users filter
above is, when it was not cut. Jira's people (the assignees of the newest work items) are never
complete. The people seen on pull requests are no list of everyone and do not make one complete.
On a list that is not complete only an exact identifier or the whole display name resolve; a part of
a name is refused naming who it could be (`did you mean Jane Doe (jdoe)? name them whole`).

The Cloud members and the people seen on the newest pull requests are read up to 200 and 50: a
larger workspace's member the pull requests did not show is not found by display name, a part of a
name is refused (the list is cut), and the refusal's `looked` says where it looked. Two sources of one account are one person (they share an
identifier, a UUID or an account id). Cloud's person is sent as the `{uuid}`, which `bkt`
takes for both `--reviewer` and `--remove-reviewer` (`reviewerIdentity`, `matchesCloudUser`) and
Atlassian no longer takes a `username` for (deprecated); the identifier an agent reads is the
nickname, else the account id.

### Reviews

`forge` `review {number, verdict, body?, comments?}` (`docs/tools.md`, "The forge") submits a
review: `comment`, `approve` or `request_changes`, with comments on lines of the diff. **`approve`
and `request_changes` are held for the user in every mode, Full included**, and the judge never
decides them; `comment` is to judge like the other writes. Each is done once the same checks as
`comment` passed (the remote leads where the forge is declared, the repository is the place's),
and an approval or a change request is refused, once allowed, when the pull request is not open.

- **GitHub**: one call of the review API, `gh api repos/<owner>/<name>/pulls/<n>/reviews
  --hostname github.com --method POST --input <file>`, the file holding `{"event": "COMMENT" |
  "APPROVE" | "REQUEST_CHANGES", "body": …, "comments": [{"path", "line", "side": "RIGHT",
  "body"}], "commit_id": …}` (GitHub's documentation, "Create a review for a pull request";
  `gh pr review` takes no comment on a line). `commit_id`, for an approval or a change request, is
  the head the card was built on (`gh pr view --json headRefOid`). The file is removed when `gh`
  ends. A line that is not in the diff is
  GitHub's own refusal, and nothing is posted.
- **Bitbucket**: `bkt pr comment <id> --text <body>`, then one `bkt pr comment <id> --text …
  --file <path> --to-line <n>` for each comment, then the verdict: `bkt pr approve <id>` or, on
  Cloud, `bkt api /repositories/W/R/pullrequests/<id>/request-changes --method POST`. The verdict
  comes last, so that a failure before it leaves the pull request without it, and the failure says
  what had already been posted. **`request_changes` on Data Center is refused** with nothing posted:
  `bkt` has no command for it, and the API asks for the user's own slug, which Flottille never
  asks for.

**An approval or a change request is given on the head the user read.** The card says `Its head:
<commit>` (GitHub's `headRefOid`; Bitbucket's page, Cloud `source.commit.hash`, Data Center
`fromRef.latestCommit`), the answer reads it again and does nothing when it moved (the
request waits for the user again, on the new head), and the state and the head are read again before the post.
A pull request whose state or head cannot be read is refused, before the card and after it: an
approval is never given on one nobody could look at. On Bitbucket a review that stops half way
says how many comments the forge took (`3 of 10 line comments`) and records them as the agent's.

**These shapes (the review API's body, `request-changes`, `bkt pr comment --file --to-line`) are
assumed from the forges' REST documentation and `bkt`'s help (v0.37.0), not seen on a real server,
and the maintainer checks them.** What was posted is recorded like a comment (the body and each
comment on a line), so that it is read back as an agent's.

### A pull request for a review

Review reads a pull request of the project's forge, by its number, to review it (`docs/tools.md`,
"Review", `review {action: start, pull_request}`, #1091). The repository is the one the call names
or the project's only one, its forge declared and checked against its remote as for any read; one
with no forge is refused (`no forge set for this repository`), a pull request the forge does not
have is refused (`acme/app has no pull request #99`), before anything is fetched. Reading it gives
the branch it merges into and where its head is fetched from, with the user's own `git` over
the repository's remote (`git::output_remote`, no shell, `--end-of-options` before the remote and
the refspecs): GitHub's `refs/pull/<n>/head`, which a fork's pull request has too; Bitbucket Data
Center's `refs/pull-requests/<n>/from`; Bitbucket Cloud has no ref of a pull request, so its
source branch, `refs/heads/<branch>`, which a pull request from a fork has not (refused, and so is
a branch name git does not take). The head and the base branch are fetched into refs of Flottille's
own (`refs/flottille/review/…`, deleted as soon as the place holds the head), never into the user's
branches nor their remote-tracking refs. Nothing is written on the forge.

### Review threads

A comment on a line of the diff and its replies are a **review thread**. `forge show` with
`detail: full` gives each, after the comments: its id, the file, the line (or `lines 2 to 4`) and
the side (`new`, the file after the change, or `old`), whether it is resolved, whether it is
outdated (the code changed since: the line is the one it was written on), then its comments in
order with their author, their date and their text, cut and masked as the other comments, a
reply an agent posted said as such. A thread's comments are not said again among the comments.
Without `detail: full`, a forge whose threads were read counts them (`review threads: 3, 1
unresolved, read them with …`).

- **GitHub** has its threads in its GraphQL API alone: `gh api graphql --hostname github.com -f
  query=… -f owner=… -f name=… -F number=…` reads `repository.pullRequest.reviewThreads(first:
  100)` (`id isResolved isOutdated path line startLine originalLine originalStartLine diffSide`,
  and each thread's first 100 `comments`: `author.login body createdAt url`); an outdated thread
  says no `line`, its `originalLine` is said. They are read with `detail: full` alone, and the
  answer says when the pull request has more than 100, and a thread with more comments than the
  100 read (`totalCount`: `130 comments, only the first 100 shown`). The REST API, which
  Flottille prefers, says neither a thread's resolution nor keeps a reply in it.
- **Bitbucket Cloud**: the inline comments among those every read already gives (`inline {path,
  from, to, start_from, start_to, outdated}`), a thread being an inline comment that answers none
  with every comment that answers it (`parent.id`), named by its first comment's number; resolved
  when that one has a `resolution`. `to` is the new side's line, `from` the old side's.
- **Bitbucket Data Center**: the `COMMENTED` activities with a `commentAnchor {path, line,
  lineType, fileType, orphaned}` and their nested replies; `fileType: FROM` or `lineType:
  REMOVED` is the old side, `orphaned` outdated; resolved by `threadResolved` where the server's
  version has it, a task (`severity: BLOCKER`) by its `state` (`RESOLVED`), and a thread whose
  comment says neither has no resolved state, said so.

**`forge reply {number, repository?, thread, body}`** answers in a thread and **`forge resolve
{number, repository?, thread, resolved}`** marks it resolved (`true`) or not (`false`). Both are
writes, judged like `comment` (`it replies in a review thread on the forge`, `it resolves a review
thread on the forge`, `it opens a resolved review thread again on the forge`), answered at once,
the result later; the card says `It replies in the review thread <id> of pull request #<n>` and
the body whole, or `It marks the review thread <id> of pull request #<n> resolved`. A call without
`number`, `thread`, the reply's `body` or `resolved`, or whose `thread` is not one id (letters,
digits, `_`, `-`, `=`), is refused before the user is asked.

- **GitHub**: the thread is asked by its id, in one call without a page (`node(id: $thread) { ...
  on PullRequestReviewThread { isResolved path line … pullRequest { number repository {
  nameWithOwner } } } }`, the id a variable), so a thread past the first 100 is found; one that is
  not of this pull request, of a repository of the place, is refused, nothing written: a node id
  names a thread anywhere on GitHub. A thread already in the state asked is said so, nothing
  changed. Then `addPullRequestReviewThreadReply(input: {pullRequestReviewThreadId, body})`,
  whose answer's `comment.url` names the reply recorded as the agent's, or `resolveReviewThread`
  / `unresolveReviewThread(input: {threadId})`, through `gh api graphql -f query=… -f thread=…
  [-f body=…]`.
- **Bitbucket Cloud**: `bkt api /repositories/W/R/pullrequests/<n>/comments --method POST --input
  '{"content": {"raw": …}, "parent": {"id": <thread>}}'`, the answer's `id` recorded; `bkt api
  …/comments/<thread>/resolve --method POST` resolves it, `--method DELETE` opens it again.
- **Bitbucket Data Center**: `bkt api /rest/api/1.0/projects/P/repos/R/pull-requests/<n>/comments
  --method POST --input '{"text": …, "parent": {"id": <thread>}}'`; to resolve, the comment is
  read (`…/comments/<thread>`) for its `version`, then `--method PUT --input '{"version": …,
  "threadResolved": true|false}'`, or `{"version": …, "state": "RESOLVED"|"OPEN"}` for a task. A
  comment that says neither `threadResolved` nor `severity: BLOCKER` is refused (`… is on a
  Bitbucket Data Center whose comments say no resolved state …: nothing was changed; reply in the
  thread instead`). The `version` is the one read: an answer without one is a failure, never a
  `0`; a `409` (the comment changed between the read and the `PUT`) reads it once more and
  writes once more, else `the comment changed meanwhile: try again`.
- On both Bitbucket forges the thread is checked as GitHub's is: the pull request's threads are
  read as `show` reads them (the first 100 comments or activities, said when the forge has more),
  and an id that is not one of them (a comment of another pull request, a general comment, a
  reply that is not a thread's first comment) is refused, nothing written; one already in the
  state asked is said so.

A Bitbucket thread is a number: another is refused before the user is asked. **These shapes
(GitHub's GraphQL fields and mutations, Cloud's `inline`, `parent`, `resolution` and `/resolve`,
Data Center's `commentAnchor`, `threadResolved`, `state` and the `PUT` of a comment) are taken
from the forges' API documentation, not seen on a real server, and the maintainer checks them.**

### Agents never run `bkt`

The gate makes every `bkt` line an agent runs a base call, reads included (`acli` and `gh` have
their reads pass, `docs/tools.md`, "`acli` in a run"). `bkt`'s token is in the OS keychain, or in an encrypted file under the user's
configuration folder (`internal/secret/store.go:17`, `:295`, `:404`), keyed by the host
(`host/<host>/token`); no variable of ours moves either. `BKT_CONFIG_DIR` moves only the file
that lists hosts and contexts (`internal/config/config.go:245-253`), and a configuration that
names the host is all it takes to use the user's token, `bkt api` with any method included. Unlike
`gh`, whose sign-in an empty configuration folder hides, a `bkt` read would run with the user's own
token. The tokens (`BKT_TOKEN`, `BITBUCKET_*`) and `BKT_CONFIG_DIR` are still emptied from an
agent's environment (`docs/tools.md`), which keeps them out of anything it runs.

## The agent's tool `forge`

**Only an open pull request is edited.** `edit` of a merged, declined or closed one is refused
before the forge is asked to write: the state is read first (GitHub: `gh pr view`; Bitbucket: the
pull request's own page through `bkt api`, not the list's newest 50, so an open pull request
older than them is still edited, and so is one whose state cannot be read, the forge then
saying) and the refusal says the pull request is `merged`, `closed` (GitHub), `declined` or
`superseded` (Bitbucket), that nothing was written, and what to do (comment on it, or open a new
pull request). Bitbucket would answer `Can only update an open pull request`. The refusal comes
once the user allowed the call, like `close`'s, but for an `edit` of the base, refused before.

`forge {action, …}` (`docs/tools.md`, "The forge"): `list` the pull requests of the place's
repositories by state and branch, each with its author and, merged, when and by whom (what the forge
says of it), kept by `author`, or by the days they were merged (`since`, `until`: read on the forge
now, as `done` reads a period, [`done.md`](done.md)), `show` a workspace's branch's or one by its number with its
checks, reviews, comments and review threads; `create`, `merge`, `checks`, `comment`, `reply`,
`resolve`, `review` and `edit`, each to judge (a merge that waives the checks base, and a `review` that approves or requests changes).
The same `gh` (or `bkt`, for a Bitbucket repository) and the
same rules: spawned by the daemon, the repository named, its output masked, no token to the agent.
It never reaches a repository outside the agent's place, and is listed to every agent of a
project whose repository declares a forge, in `main` as in a workspace. Until #141 it was
`forge_read` and `forge_write`.

### A write cut off

One rule for **every write to a forge or a tracker** (`crates/flottille/src/cut_writes.rs`, #2354),
through `gh`, `bkt`, `acli` or Jira's REST API: a call that gives no answer in 30 s, whose program is
killed, or whose answer was lost on the way (HTTP 500, 502, 503 or 504, an end of file, a reset, a
time-out the program says itself) says nothing of what it did. It is **an unknown outcome, never a failure**, and
Flottille never sends it again by itself: it only reads.

- **It is read back**, and when the thing is there the answer is the same as if the program had
  answered, after the words `<call>: no answer in 30 s, but, read back, it is done.`:

  | Write | What is read |
  |---|---|
  | a pull request opened | the pull requests of the branch into that base, opened since the call began |
  | a ticket created | those the signed-in user created since, of that title (`gh issue list --author @me`; Jira: `project = "P" AND creator = currentUser() AND created >= "-1m"`, then each one's `created`) |
  | a comment, a reply | the last comments: that text, on that line of the diff, since the call began, by the signed-in user where the forge says who they are (GitHub, Bitbucket Cloud), and none that Flottille had recorded or the same review had posted |
  | an edit | each part that was asked (title, text, labels, people, base, draft, milestone): done when every one is as asked |
  | a merge | the state: read back as merged, the answer is that it `is merged`, by whom when the forge says it, and what became of its branch; neither the method is said nor the merge recorded as the agent's, since the user may have merged it on the forge meanwhile |
  | a close, a reopen, a status | the state; for a branch to be deleted, whether the forge still has it; for a closing comment, whether it is there (Bitbucket Cloud: the page's `reason`) |
  | a review | GitHub: the user's reviews since; Bitbucket: each comment, then the user's verdict on the page (Cloud) |
  | a link, a thread resolved, a comment changed or deleted, a milestone created | the thing itself |

- **Not there, or not readable**: `it is not known whether <what>: <why>; <what to look at> before
  asking for it again`. It names what was read (`as asked: its title; not as asked: its labels`). Two
  that match are both named, and none is chosen; one whose date cannot be read is named, never taken. A
  write that Flottille does not read back (a
  pipeline started, run again or stopped, a milestone changed, what goes through Jira's REST API)
  says the same.
- **No answer says that nothing was done unless it was read.** It is an outcome of its own
  (`Outcome::Unknown`), whose sentence stands alone: the answer to an allowed request says `was
  approved by the user, but how it ended is not certain: …`, never `but nothing was done`, and a call
  answered at once has no `the call failed`. The events and the protocol keep the word released
  clients know, `failed`, with `unknown: true` beside it.
- **A refusal of the program stays a refusal**, said at once with its words: nothing is read back.
  So is a call that never connected, which sent nothing. A status or a broken connection counts where
  a program writes one, never in a name it quotes (a label called `timed out`).
- **A command that makes several requests is read back after a refusal too** (`gh pr merge
  --delete-branch`, `gh pr create` with reviewers or labels, a close with a comment or its branch's
  deletion, a `gh pr edit` or a `gh issue edit` of more than one of the labels added, the labels
  removed, the people, the draft and the rest): it may be refused after the first was done. The answer says what is done and what is
  not; when nothing is, the refusal stands.
- **The write and its read-back take a minute at most**: 30 s for the write, 20 s for the whole
  read-back. What was checked before it, and what follows a thing that was found (its subscription,
  the checks it started), may take longer. A write of several steps stops at the one that was cut,
  and says what is done and what was not asked.

What dates a thing is the forge's clock, taken as the machine's to 5 s: with a clock further ahead,
what was made is not found, and is said not known.

A Bitbucket merge goes one step further ("`forge`'s writes on Bitbucket", above): one that is still
open is followed, and its end told by a delivery.

### A workspace's base

A workspace's pull request goes into the base its repository started from (`docs/workspaces.md`,
"The base of each branch"), and `merge` takes only the open pull request of the workspace's own
branch into that base: an agent takes it to a branch out of the project's base rule only through
the gate, below. A stacked workspace, started from another ticket's branch, would be stuck once
that branch is merged and deleted, so the base moves, and only with what the forge says:

- **A `forge edit` of `base` that succeeded** on the workspace's own pull request (from the
  repository itself, of the branch the workspace's worktree is on): the base of that repository
  becomes the new one. When the new base is one of the branches of the repository's base rule, or
  where the workspace's own stacked base went (below), the `edit` is judged as any other. **Out of
  the rule, the user is asked, once**: the call is base (a card in Ask and Auto, never the judge's;
  Full, where what is held passes, lets it through), and its first reason says both bases (`it
  moves the base of . in the workspace login from chore/2-start to release, which is not in the
  repository's base rule (main)`). The move is pinned with the request: the repository, the base
  left and the one taken. A pull request that goes into the base asked for already (moved by hand
  on the forge) has nothing written on the forge, only the workspace's base follows, on Data
  Center too, where `bkt` moves no destination. A pull request that is not the workspace's own, a
  refused edit and a failed one leave the base.
- **A base changed on the forge** (by hand, by another tool), when the `merge` is asked. Before the
  gate, the open pull request of the workspace's branch is read (one listing); when it is the
  repository's only one and goes into another base than the workspace's, the move goes with the
  merge the same way: a branch of the base rule is followed, any other makes the merge base, with
  the same reason. Once let through, the pull request is read again: the base moves if it still
  goes there, **even when the merge is then refused** (checks still running), so that it is not
  asked twice, and the answer says it moved; a pull request moved again meanwhile is refused, and
  the base stays.
- **A base branch gone from the forge** (merged and deleted, most often). Before a `create` of
  any base, and before a `merge` of a base that is not one of the repository's base rule (a
  stacked one, started with `--base`), the forge is asked whether it still has the branch (`gh
  api repos/<repository>/branches/<b>`; Bitbucket Cloud's `refs/branches/<b>`; Data Center's
  listing `branches?filterText=<b>`), never the local clone, which may still hold it. When it has
  not, the base goes where the branch went: the base of its merged pull request (`gh pr list
  --head <b> --state merged`; `bkt pr list --state MERGED`) when the forge has that base. Else it
  is the project's base branch: the first branch of the repository's base rule that the forge
  confirms it has, else the forge's default branch (`gh api repos/<repository>`'s
  `default_branch`; Cloud's `mainbranch`; Data Center's `default-branch`), the answer saying
  which, and that the branch was not found, not merged and deleted. A forge's answer that is not
  a clear "not found" (`HTTP 404` / `Not Found`, never a bare `404`: a branch named `fix/1404-x`
  is in the URL a dropped call prints; and a 404 may also be a repository the sign-in cannot see;
  on Data Center, a listing that was read and does not hold the branch) for the base, and a clear
  "found" for where it went, moves nothing. A `merge` then accepts the pull request into that
  base with nothing asked (GitHub retargets a pull request there itself when its base branch is
  deleted); into any other branch, it is a base changed on the forge.
- Nothing else: not text an agent gives, not a `forge create` with a `base` by itself. The pull
  request it opens goes into another base than the workspace's, so its next `merge` takes the
  workspace's base there, as for a base changed on the forge.

**A merge always says into which branch it goes**, on the card, to the judge and in the answer: `It
merges #12 into main`, and when the workspace's base moves, both: `It merges #12 into main, which
the base of the workspace login moves to, from chore/2-start`. The branch is pinned with the
request, moved base or not: a merge that would go anywhere else once let through is refused, to be
asked again.

**What cannot succeed is refused before the user is asked**: a `merge` with no open pull request of
the branch, or only a fork's, an `edit` onto a base the forge has not got, that `bkt` cannot write,
or of a pull request that is not open, and either when the forge cannot be read. A `merge` into
another base that none of the above lets through (an exception asked with it, several open pull
requests of the branch) is refused so too, and the refusal names the way: `call forge edit with
number 12 and base release from the workspace, then merge`. On Bitbucket, a pull request older than
the newest 50 `bkt` lists is read by its number, on its own page: `edit` and `close` name it, and
`merge` does with `number`. A `merge` that names a `number` takes that pull request alone, one of
several of the branch included: one that is not an open pull request of the branch is refused.

`create` takes an optional `base`, the branch the pull request goes into in place of the
workspace's (`gh pr create --base`, `bkt pr create --target`), refused before anything is opened
when the forge has no such branch, and it does not change the workspace's base (a later `merge`
does, above). Without it, a
workspace whose base branch is gone from the forge opens the pull request into where that branch
went, else into the project's base branch, as above, and says so in the answer.

A move is made from the base its decision was read at: written only if the record still holds
that base (one transaction), else the record is left and the answer says the base moved meanwhile
(two sessions of one workspace, a `merge` and a `forge edit`, cannot undo each other).

Each move is recorded (`workspace.base_changed`, `docs/events.md`), shown under the repository on
the workspace's card as its base's note (`moved from chore/2-start: …`), and told to the
workspace's sessions as a delivery (`[flottille:workspace-base]`), which is the line in their
history: `The base of . in the workspace login moved from chore/2-start to main: …. Its pull
requests go into main now.` There is no `workspace` action to set a base by hand.

## The CI family

An agent asked to "run the CI for the tests" runs it itself: `forge` lists what can be run, reads
the recent runs, a run's steps and a step's log, runs **any pipeline of any branch** of the place's
repositories with **any variables**, stops a run and acts on one of its steps. There is no list of
allowed pipelines in Flottille: a deploy pipeline is run like the others, and the gate decides as
for every forge write (Full runs it, Ask holds it for the user, Auto asks the judge). `rerun`
(the failed jobs again; `checks` until 0.7.3) stays as it is. The repository is one of the place's, its declared forge
checked against its remote, as for `comment` and `edit`. The branch is the one named (`branch`,
which git must take for a branch's name), else the one the workspace's repository is on now, else,
in `main`, the one the project's checkout is on. A `run` that names no branch has it worked out
**before the gate**, and put in the call: the card and the judge say where the pipeline will run
(`branch` in its arguments, and `branch_from`, `workspace` or `folder`, which an agent never
sets), and what the user allows is exactly what is run.

**A run never starts on a branch it did not say.** (1) The answer names the branch and where it
came from: `The pipeline custom: nightly was started on fix/login, the branch your workspace is
on, in acme/api: #43, …` / `…, the branch you named, …` / `…, the branch the project folder is on:
name branch to run another, …`. (2) In `main`, a run on the project folder's branch is **refused
before the user is asked** when that branch is the one the agent's own pull request goes into:
`refused: you are in the project folder, on develop; your pull request #12 is on fix/login: name
branch "fix/login"`. The agent's pull requests are those its `forge` subscriptions follow, which
keep the pull request's head and base as the forge said them when it subscribed; an agent that
follows none is not refused, only told. (3) What the forge created is read back (Bitbucket `bkt
api …/pipelines/{uuid}`, `target.ref_name`, the uuid from `bkt pipeline view <run> --json`; GitHub `gh run view <run> --json
headBranch`): a run on another branch than the one asked is **stopped** (as `stop` does) and
answered as a failure naming both branches, and is not followed; a read that fails or names no
branch does not fail the run, the answer says it could not be read back (on Bitbucket the run is
then said `asked on` the branch, not `started on` it). (4) `runs` says each
run's branch and commit (`on fix/login at 1a2b3c4`), `run_view` the run's, and the delivery that wakes the agent at a run's end names it
(`run #43 of api (custom: nightly on fix/login)`).

| Action | GitHub (`gh`) | Bitbucket Cloud (`bkt`) |
|---|---|---|
| `pipelines {repository?, branch?}` (read) | the workflows of `.github/workflows/` that accept `workflow_dispatch`: name, file, inputs (required, type, options, default, description) | the pipelines of `bitbucket-pipelines.yml`: `default`, each of `branches`, `tags` and `pull-requests` by its pattern, each `custom` by its name with the variables it declares (default, allowed values, description) |
| `runs {repository?, branch?}` (read) | `gh run list -R … [--branch <b>] --limit 20 --json databaseId,workflowName,status,conclusion,event,headBranch,headSha,createdAt,startedAt,updatedAt,url` | `bkt api /repositories/W/R/pipelines/ --param pagelen=50 --param sort=-created_on [--param target.ref_name=<b>]`, the API giving the branch's runs (the newest 50 of the branch, so a quiet branch's older runs are found): `build_number`, the selector, `state`, `target.commit.hash`, `trigger.name`, `created_on`, `duration_in_seconds` |
| `run_view {repository?, run}` (read) | `gh run view <run> -R … --json databaseId,workflowName,status,conclusion,headBranch,headSha,url,jobs` | `bkt pipeline view <run> --json`: `steps[]` (`name`, `uuid`, `state.name`, `state.result.name`); the branch and the commit, which `bkt` leaves out, from `bkt api …/pipelines/{uuid}` |
| `run_logs {repository?, run, step, find?}` (read) | `gh run view --job <id> -R … --log`, the job found by its name or id among the run's | `bkt pipeline logs <run> --step <uuid>`, the step found by its name or uuid |
| `run {repository?, pipeline, branch?, variables?, follow?}` (write) | `gh workflow run <file> -R … --ref <b> -f k=v…`; the answer is the run's link when `gh` prints it | without variables `bkt pipeline run --ref <b> [--selector-type <t> --selector-pattern <p>]`, the run's number read by its uuid (`bkt api …/pipelines/{uuid}`) when it prints no `#N`; with variables the REST call through `bkt api` (table above); the answer is the run's number and link |
| `follow_run {repository?, run}` (read) | `gh run view <run> -R … --json status,conclusion,startedAt,updatedAt,jobs,workflowName,headBranch,url` | `bkt pipeline view <run> --json` ("Following a run"); once, when it is asked, `bkt api …/pipelines/{uuid}` for its pipeline and branch |
| `stop {repository?, run}` (write) | `gh run cancel <run> -R …` | `bkt api …/pipelines/{uuid}/stopPipeline --method POST`, the uuid read with `bkt pipeline view` |
| `step {repository?, run, step, do: start \| rerun}` (write) | `rerun`: `gh run rerun <run> -R … --job <id>`; `start` is refused | refused, naming why |

- **What can be run is read from the branch's own files**, through git, not from the forge: the
  file as `<remote>/<branch>` holds it (as last fetched, what the forge runs), else as the local
  branch holds it, which the answer says (`… is not on origin as last fetched, and the forge runs
  what is pushed`). YAML is read with `serde_norway`, merge keys (`<<: *anchor`) applied, so a
  custom pipeline whose variables come from an anchor lists them. A file that cannot be read
  says which of three it is: not in that commit, git could not give it (git's words), or it is
  there and the parser refuses it (its message, line and column); a merge key that cannot be
  applied is said and the rest is listed; **a key repeated in a mapping is read as the forges read
  it, the last one kept** (strict YAML refuses it; Bitbucket and GitHub run the file), and said
  beside the list: `bitbucket-pipelines.yml: pipelines.custom.check-all is defined twice (lines
  12 and 18); the last one is listed`, the lines being the file's (a file that also has a syntax
  error is still refused, with that error's line and column); a GitHub workflow that cannot be
  parsed is named under `Not read:` and never hides the others. **A file past 1 MiB is not read**: its
  size is asked first (`git cat-file -s`) and `pipelines` refuses past the limit, saying the size
  and the limit (a Bitbucket file refuses the call; a workflow is named under `Not read:`); `run`
  needs no file. GitHub runs a workflow by `workflow_dispatch`
  only when the file is also on the default branch: that is GitHub's own refusal, passed on.
- **A pipeline is named as `pipelines` lists it**: Bitbucket `default`, `custom: <name>` (a bare
  name is a custom one), `branches: <pattern>`, `tags: <pattern>`, `pull-requests: <pattern>`;
  GitHub the workflow's file (`e2e.yml`), or anything `gh workflow run` takes.
- **Variables** are `[{key, value, secured?}]`: a Bitbucket pipeline's variables, a GitHub
  workflow's inputs. A key is letters, digits, `_` and `-` on GitHub; **on Bitbucket letters, digits
  and `_`, not starting with a digit**, and any other is refused before the user is asked, saying
  the rule (Bitbucket refuses it itself). On Bitbucket a run with variables goes
  through the REST call, not `bkt pipeline run --var`: `--var` is a list flag that splits a value
  at its commas (`PREVIEW_JOBS=api,web` would be two), and has no secured variable.
- **A secured variable** is sent as Bitbucket's `secured: true`, and its value is in no record of
  the call (`[masked]` in the arguments stored, shown to the user and given to the judge), nor in
  any answer, whatever the forge echoed. **A value of fewer than 3 characters** (`4`, `ab`) would
  garble every answer and record it appears in (`#43`, `table`): it is hidden only where it is
  echoed as the variable's value (`KEY=value`, `"value": "…"`), never elsewhere; a value of 3
  characters or more is hidden wherever it appears, as before. GitHub has no secured input: the value is still masked
  the same way in Flottille, and sent as an input.
- **Steps.** Bitbucket Cloud's REST API has no call that starts a manual step nor runs one step
  again: its steps are read only (`GET …/steps/`, `…/log`), and only a whole pipeline is run or
  stopped (checked in Atlassian's OpenAPI description, `swagger.v3.json`, and Atlassian's own
  answers, feature request BCLOUD-21591). `step` there is refused, naming why and the run's page.
  GitHub has no manual step: a job that waits is held by its environment's reviewers, a protection
  the user set for people, which an agent never answers for them; `start` is refused saying so,
  and `rerun` runs one job again (with what it needs, as `gh run rerun --job` does).
- **Bitbucket Data Center** has no pipelines `bkt` can read or run: every action of the family is
  refused naming why, before anything is asked of the forge.
- **Read like the rest**: every output is masked, a log is cleaned of what a terminal adds and cut
  like every long tool result (`docs/tools.md`, "Long results").
- **Assumed, and the maintainer checks it on his Bitbucket**: the run body's shape (`target`,
  `selector`, `variables`) and the answer's `build_number`, from Atlassian's REST documentation;
  that the API's page of a run gives its branch (`target.ref_name`, which the read-back of a run
  needs); whether `bkt pipeline run`
  prints the run's number (when it does not, the answer says `forge runs lists it`).

The window says what an agent did to a run like its other forge writes, in the session's list of
what was written: `Ran a pipeline` with the pipeline's name and **the link of the run** (the
`link` of the call's `agent.tool_served`, `docs/events.md`, which the daemon takes from the answer
when the forge gave one), `Stopped a pipeline` with the run's number and `Ran a job again` with
the run's number and the job's name. A call that was refused or held is none of them.

### Following a run

An agent that starts a run waits for it: `run` **follows the run it started** unless it is given
`follow: false`. The following is a subscription of the source `run` (`docs/design.md` §5.6), with
no time of its own, and its answer ends with `Followed until it ends: a delivery wakes you then,
and once if it waits on a manual step, so no wake is needed; forge unsubscribe {"run": 43,
"repository": "api"} stops following it.` (the repository named when the project has several). A subscription to the pull request of the run's branch does not follow the run:
its `checks` is the end of the pull request's checks, which its answer names as they run, and it
names the runs the agent already follows there (`docs/tools.md`, "The forge").

- **Read by the rounds of the items**, with the pull requests of the run's repository ("Subscriptions"
  below): one request a followed run in each round, `bkt pipeline view <run> --json` (its
  `pipeline` and `steps`) or `gh run view <run> -R … --json status,conclusion,startedAt,updatedAt,jobs`,
  as often as the rounds come, and nothing at all when no run is followed there.
- **Its end wakes the agent**, a `subscription` delivery that names the run (its number, its
  repository, its pipeline, its branch and its link), says its result as the forge does
  (Bitbucket `successful`, `failed`, `error`, `stopped`; GitHub `success`, `failure`, `cancelled`…)
  and its duration (Bitbucket `created_on` to `completed_on`; GitHub `startedAt` to `updatedAt`),
  and for a failure the failed steps (jobs) by name, no log: `run_logs` reads it. The following is
  then over. Its session keeps the run and its result as the last followed run that ended, which
  its tree's line says (`run`, `docs/protocol.md`) and its pilot counts as a red check when it
  ended red (`docs/design.md` §10, "A pilot sums up"), until the next one that ends; a run
  `follow_run` finds over already takes its place the same way.
- **A wait wakes it once**: a Bitbucket run paused on a manual step (the step named, someone
  starting it on the run's page), a GitHub run held by its environment's reviewers. The following
  goes on until the run ends; the same wait is not said twice.
- **A run that cannot be read** for 30 minutes (the forge down, `bkt` without a context, the run
  gone) is said once, `It cannot be read now: <why>`, and the following goes on: nothing more is
  said of it until it is read again. A subscription to a pull request or a ticket says it the same
  way, once its source failed for 30 minutes, its repository or its tracker is no longer declared,
  or the item was removed. Meanwhile neither is a wait (`docs/bots.md`, "What it waits for").
- **A run the agent did not start** (by hand on the forge, by a push outside the pull request's
  checks, by a schedule) is followed with **`follow_run {repository?, run}`**, the same following
  as `run` makes, its answer ending the same way. The run is read once, in the repository named,
  one of the agent's place: one that cannot be read there (a number of another repository) is
  refused, `refused: the run 43 of acme/web cannot be read: …; forge runs lists its runs; nothing
  is followed`; one that ended answers its result at once, as its delivery would (`It ended failed
  after 4 min 5 s.`, the failed steps), and follows nothing (`Nothing is followed: it has
  ended.`); one the agent follows already, started or followed, is followed once (`You already
  follow the run #43 of api …`). `runs` ends each line of a run the agent follows with `, you
  follow it`.
- **It ends** with the run, when the agent ends, or with `unsubscribe {run, repository?}` (or the
  user's Cancel), `repository` needed when the project has several, a run's number being of one
  repository; a following cancelled while a round reads its run is neither written back nor said; `forge show` lists it under `Your subscriptions:` (`- run #43 of api (custom:
  nightly on app/login): until it ends`), the window's rail as `Run #43 of api`, since when.
- **A run whose number the forge did not say** (GitHub printed no link, `bkt` neither a number nor a
  uuid) is not followed, and the answer says so.
- **Assumed**, and the maintainer checks it on his Bitbucket: that `bkt pipeline run` prints the
  new run's uuid (`✓ Triggered pipeline {…} on …`) when it prints no number; that `bkt pipeline
  view --json` gives the run's `state` (`name`, `result.name`) and `created_on` and `completed_on`;
  that a run waiting on a manual step says `state.stage.name` `PAUSED`; a run not paused with one
  step done, none running and the next `PENDING` waits for a runner or sits between two steps, and
  is not said to wait.

### Routines

A routine that runs on an event (`docs/design.md` §5.10) reads nothing on its own rhythm: what it
waits for is read by the rounds of the items, as a subscription's is.

- **A review asked of the user** is a pull request whose `details.requested` holds the user (whom
  the forge says they are signed in as, `docs/items.md`, "Stored") when the round before did not:
  a pull request first seen with it counts, one whose asked reviewers were never read before does
  not. Only people are matched, by their login: a review asked of a team is not the user's, even
  one of theirs, and Bitbucket, whose pull requests name their reviewers by display name, says no
  `requested` (its reviews asked are not read yet).
- **A mention** is `@login` in a new comment, its capitals aside, by someone else: a comment of the
  user's own, and one Flottille recorded as posted by an agent (as the user), is no mention.
- A live read (`forge show`, a subscription's) that stores an item before the round hears what
  changed in it as the round would, so that the round after it, which finds nothing new, loses
  nothing.
- **A workflow run that ends** is read with the pull requests of its repository, by their round,
  one conditional request a branch waited for ("One read for every reader") and none while no
  routine waits: `gh api 'repos/<owner>/<name>/actions/runs?per_page=50[&branch=<branch>]'`, the REST answer, which says each run's head repository (`gh run list` does
  not). A run is the routine's event once it is `completed` and was not in the routine's last
  read: the first read is no event (what ended before is not news), and the runs read are kept in
  the store once what they said is held, so that a restart of the daemon neither misses one that
  ended meanwhile nor says one twice. The workflow is its file (`nightly.yml`) or its name. How it
  started is GitHub's `event`: `schedule`, `push`, `workflow_dispatch` (`manual`) or
  `pull_request`; `any` is the first three only, what the repository's own people start: a run
  of a pull request, `pull_request_target`, a comment's (`issue_comment`) or another workflow's
  can be an outsider's, and counts only for a routine that names `pull_request` (the
  `pull_request` event alone). **A run whose head repository is not the repository itself (a
  fork's) never counts**, whatever its branch is called. It failed when its `conclusion` is
  `failure`, `timed_out` or `startup_failure` (`cancelled` is no failure).
- **Not yet**: the pipelines of Bitbucket for a workflow run (its runs are read for `forge runs`
  only).
- **Assumed**, and the maintainer checks it on a real forge: that `gh pr view --json
  reviewRequests` lists `{login}` for a person and `{name}` for a team, that the runs' REST answer
  is `{"workflow_runs": [{"id", "name", "path", "display_title", "event", "status", "conclusion",
  "head_branch", "html_url", "head_repository": {"full_name"}}]}`, and that asking a review
  moves the pull request's `updatedAt`, which is how a round of what changed lists it again.

## Why a check failed

A pull request that is "failing" tells an agent nothing it can fix. So `forge` `show`, of a
workspace's branch as of a number, says after the checks, for **each failed check**, the end of its
log, or why there is none:

```
  failed jobs (1):
  - test: the last 5 of 212 lines of its log:
    test login::form ... FAILED
    …
  - ci/outside: no log: it is not a GitHub Actions job, see https://ci.example.com/builds/5
```

- **GitHub**: a failed check run whose link is a GitHub Actions job
  (`…/actions/runs/<run>/job/<job>`, `detailsUrl` of `statusCheckRollup`) is read with `gh run
  view --job <job> --log-failed -R github.com/owner/name`, which prints the failed steps of that
  job. A commit status of another CI, a check with no such link, and a log that `gh` cannot read
  (expired, not ready) say so (`no log: …`); the pull request is still shown.
  Its markers are GitHub's workflow commands (`##[group]`, `##[endgroup]`, `##[error]`, printed
  by the runner itself): the lines kept are those after the `##[endgroup]` that closes the last
  `##[group]Run …` (the command and its `env:`), up to the last `##[error]` line, which is kept.
  A log with no `##[error]` line keeps its end. This is a change for GitHub too: the command
  echoed with its `shell:` and `env:` block, and what follows the last error, are no longer shown.
- **Bitbucket Cloud**: a failed check whose link is a Pipelines build of the repository
  (`https://bitbucket.org/<workspace>/<repo>/pipelines/results/<build>`, the `url` of the commit
  status) names the build number, which is all `bkt` needs. The first failed step is found with
  `bkt pipeline view <build> --json` (`steps[].state.result.name` is `FAILED` or `ERROR`) and its
  log is read with `bkt pipeline logs <build> --step <uuid>`. A status of another CI, or of
  another repository, says so (`no log: it is not a Bitbucket Pipelines build, see …`). Its lines
  have no names nor timestamp to drop.
- **The failing command's output** (Bitbucket Cloud): the log of a step holds its setup, each
  script command, then Bitbucket's teardown, and an agent needs the part of the command that
  failed. The kept lines are the output of **one command**, from its echo (`+ <command>`) to the
  next command echoed, the **teardown**, or the end of the log, the command line included. It is
  the **first command whose output has a line that looks like an error** (the words `error`,
  `failed` or `panicked`, as "The line that says why" below), else the last command echoed. A
  step with an `after-script` echoes the commands of the cleanup after the one that failed, so
  the last command echoed is not the failing one. In between, a run of 3 or more `NAME=value` lines (capitals, digits and `_` in the
  name) is an environment listing and is left out; a command that is only `env`, `printenv`,
  `export` or `set` is not taken for the failing one. When no command is echoed, or nothing
  is left, the end of the log is given as before, and the line says `lines of its log` instead
  of `lines of the failing command's output`.
  - **Documented** by Atlassian: the test reports are searched for in the "Build Teardown"
    phase, with the lines `Searching for test report files in directories named …`, `Found
    matching test report file …`, `Located test suite containing …`, `Finished scanning for test
    reports.`, `Merged test suites, total number tests is …` and `Uploading test results`
    (support article "Successful test reports not showing in the Pipelines UI"). The first one
    is the teardown marker.
  - **Assumed**, from logs seen and not from documentation (Atlassian describes no log format):
    that each script command is echoed as `+ <command>`; that the `script` commands are not told
    from the `after-script` ones (neither the log nor the step that `bkt pipeline view --json`
    returns holds a marker or a command list that does: Atlassian documents `script` and
    `after-script` in the pipeline's file only), so the failing command is the first that printed
    an error-looking line, which is wrong when an earlier command that succeeded printed one, and
    when no command did the last one is taken, which is an `after-script` command if the step has
    one (output that itself starts with `+ ` ends a command too); that a teardown line starting
    `Searching for files matching artifact pattern`, `Uploading cache` or `Uploading artifact`
    comes after the commands; that an environment listing is `NAME=value` lines. Each marker is
    a constant of `crates/flottille/src/forge/logs.rs`: a wrong one makes the log fall back to
    its end, or to a wrong part, never to an error.
- **Bitbucket Data Center**: `no log: bkt gives no job logs, read it on Bitbucket`; `bkt` has no
  pipelines there.
- **The whole log**: each failed job whose log was read has one more line after its lines, the
  exact call that reads all of it, `forge run_logs` (`Read the whole log with forge {"action":
  "run_logs", "repository": "api", "run": 31, "step": "{…}"}.`): the run is the GitHub Actions run
  or the Bitbucket build, the step is the GitHub job's id or the Bitbucket failed step's uuid, and
  `repository` is the workspace's repository, given even when it has only one. The line adds
  that `find` reads only the lines that hold a text. A job with no log has no such line.
- **Searching a log**: `run_logs` with `find: <text>` gives the lines that hold the text, case aside
  (no expression), as `<number>: <line>`, with two lines around each as `<number>- <line>` and
  `--` between two groups, the first 20 and how many there are in all, or says no line holds it.
  The log is read as without `find` (one call), made plain and masked, then searched: a secret is
  never found by its value, and a line is looked in as the agent would read it. `find` on another
  action, or empty, is refused.
- **Cleaned**: the job's and step's names and the timestamp that start every line, the colours and
  the carriage returns of a terminal are dropped; the empty lines at both ends too.
- **Bounded**: the last 40 lines of a job, 4,000 bytes at most (the oldest lines go first, whole;
  one line longer than that keeps its end), the logs of 5 jobs at most and 12,000 bytes in all.
  What is left out is said (`the last 40 of 212 lines`, `no log: at most 5 logs and 12000 bytes
  are given`), never silently dropped.
- **Masked** like every output, before it is kept or shown.
- **Only `forge` `show` asks for it.** The state the window watches (`workspace.forge`, `workspace
  show`) holds no log and calls `gh` no more than before.

## How long CI takes

An agent that waits on its pull request's checks is told how long they usually take, as
information: a subscription needs no duration, it lasts until the pull request is merged or closed
("Subscriptions" below). So `forge` `show` of a pull request (the workspace's branch's or one by
its number) and the answer of `forge` `subscribe` carry one line about the repository's recent CI
runs, when there are finished ones to measure:

```
Recent CI runs of acme/app took 4 min on average (3 to 6 min, last 5).
```

- **GitHub**: `gh run list -R github.com/owner/name --status completed --limit 20 --json
  conclusion,startedAt,updatedAt`. A run counts when its conclusion is `success` or `failure`
  (cancelled, skipped, timed out and the like measure nothing) and its time is `updatedAt` minus
  `startedAt`, the nearest `gh` gives to a run's end.
- **Bitbucket Cloud**: `bkt pipeline list --limit 50 --json` (the page maximum, "A page is 50
  at most"). `bkt` v0.37.0 prints no duration, only `created_on` and `completed_on`
  (`pkg/cmd/pipeline/pipeline.go:357-386`, `pkg/bbcloud/client.go:139-152`); a pipeline counts when
  its `state.result.name` is `SUCCESSFUL`, `FAILED` or `ERROR` (`STOPPED` and one still running
  do not) and its time runs from creation to completion, so a wait in the queue is part of it,
  which is what an agent waits for.
- **Bitbucket Data Center** has no CI API in common: nothing is said and nothing is asked.
- The **last 5** finished runs of the repository, any branch, newest first; the average, the
  shortest and the longest are rounded to the minute (1 at least). A run of no time is left out.
- **One read**, made only when `forge` `show` or `forge` `subscribe` runs, never by the rounds
  of the items (which a subscription hears) nor the watch of a client. **A read that fails** (`gh` or `bkt` failing, an answer in a
  shape not expected) is not an error: `show` and `subscribe` answer without the line.

Nothing is sized by those runs: `forge` `subscribe` without `minutes` has no deadline, and with
`minutes` the agent's deadline is kept; the answer carries the line either way.

## Subscriptions

The pull requests the daemon keeps up to date are a source of events of the subscriptions
(`docs/design.md` §5.6). A session is subscribed without asking to its own pull request ("The
session's own pull request" below). Each round of the items compares what it read of a pull request
with what the store holds of it and says what changed as `item.*` events ([`items.md`](items.md),
"Events"); a subscription to that pull request is offered them once they are stored, as the
events it names, and wakes the agent at each read that holds some, until the pull request is
merged or closed: the agent subscribes once, and is never asked to subscribe again. The events of
one round are one delivery, the deliveries of a round ring the agent once, and those that come
while it is in a turn are pumped together, in order, at its end. When the logs of failed jobs are
read for a `checks` delivery, what comes for the subscription meanwhile is kept and delivered with
it, after the checks.

- `checks` (`item.checks`): none runs now, and one was running, the head commit changed or it had none
  (a run that starts after the push was read: `items.md`, "A push read before its checks exist"); the
  delivery is a summary, not the logs: how many passed, failed and were skipped, then for each
  failed job (three at most, the others counted: `and 5 more failed, not listed`) its name, how
  long it took and the line that says why it failed, and where the details are
  ("A wake about failed checks is a summary" below);
- `review` (`item.reviewed`): a review that was not there (GitHub: its state, not `pending`;
  Bitbucket: a reviewer's new verdict), with its author, state and an excerpt (200 characters, on
  one line);
- `approved` (`item.approved`): the pull request's review decision **becomes** approved, from any
  other state, once: GitHub's `reviewDecision` turns `APPROVED`; Bitbucket (Cloud: `approved` on
  each reviewer participant; Data Center: `APPROVED` on each reviewer) every reviewer has approved
  and none asks for changes, a pull request with no reviewer never. Where `review` wakes the agent
  at each reviewer's verdict, this wakes it once the review as a whole is approved, so it need not
  read the pull request to know. **A person is said by display name and identifier** (#795: `approved
  by Alice (alice), Bob (bob)`, `A review by Bob (bob): approved`, `A comment by Carol Poe (cpoe)`,
  and `reviewers: Bob (bob) approved` in `forge show`), so the agent can name them back to `forge`
  (`docs/tools.md`, "People"): a Bitbucket Cloud person's nickname (else account id), a Data Center
  user's login; on GitHub the login is the author's name already and is said alone. The
  delivery says who approved and the checks in one line
  (`checks: 12 passed`, `checks still running`, `checks: 2 failed`, `checks: 2 skipped`, `no checks`), as the round
  stored them. It is judged against the decision the item held before the round, not read again
  from the forge: a decision already approved when the agent subscribes (`show` says it), or read
  approved again by a later round, is no event; one that goes back (a new commit dismisses it, a
  reviewer asks for changes) and is approved again is a new one. **On GitHub a repository whose
  base branch requires no review has no decision** (`reviewDecision` stays empty, stored as
  `null`), so `approved` never comes there, whatever the reviews; `subscribe` says so when it is
  asked for such a pull request (`This repository asks for no review, so approved will not come;
  subscribe to review.`), and `review` is the event to wait for. The decision going from none to
  approved, if a review is required later, is an `approved` like any other. It is not told for a pull request
  that is merged or closed by the same round, which has its own event, and `from` does not filter
  it: it is the review as a whole, not one person's;
- `comment` (`item.commented`): a comment that was not there, with its author and an excerpt, the
  newest five of a round at most;
- `merged`, `closed` (`item.merged`, `item.closed`): the pull request's state became that; either
  ends every subscription to it, said (`The pull request #12 of api was merged: your subscription
  to checks is over.`); on GitHub it says who did it (`was merged by maya`), as the issue's events
  give it (`docs/items.md`, "Who did it"), and `by someone the forge does not name` when they
  cannot be read.

`forge subscribe` reads the pull request once and stores it before the subscription opens: what
is already so is no event. It finds the pull request by the workspace's branch, or by `number` and
`repository` (a pull request of the project's repository that no workspace of the agent holds): the
events, the wake and the end are the same, and the subscription says `pull request #12 of api` with no
workspace. A round that fails changes nothing. A subscription hears as often as
the rounds come: every minute while a window is connected, every five otherwise. **A bot**, for `from: people`, is a GitHub author whose
login starts with `app/` (as `gh` says an app) or ends with `[bot]`, or that `gh` says `is_bot`;
this is assumed from `gh`'s output, and the maintainer checks it on a real pull request. A
Bitbucket author is always taken for a person: what says a bot there is not read. **What
Flottille posted** is recorded (below), and `from: people` leaves it out, whichever agent posted it:
the user's own comments, written under the same account, wake the subscription.

### The session's own pull request

An agent hears of what happens outside only when it is subscribed, and one that subscribed on its
own once did not on the next pull request (#793). So a session is subscribed to its own pull request
without asking, always: there is no switch and no setting, in Settings nor per project (#2630).

- **Two of them**: the pull request it opens (`forge create`), and its own opened another way (on its
  workspace's branch, seen opening by the rounds of the items, `item.opened`). To every event
  above, **from people only** (`from: people`): what a bot or an agent wrote never wakes it.
- **Until the pull request is merged or closed**, the agent ends, `unsubscribe`, or the user's
  **Cancel** on the session's list of subscriptions: the rules of every subscription. A `subscribe`
  of the agent's own to the same pull request replaces it.
- **Said where it starts**: `forge create`'s answer (`You are subscribed to it until it is merged
  or closed: checks, approvals, reviews, people's comments. unsubscribe to stop.`), and a delivery
  `[flottille:autosubscriptions]` for one opened another way. The tool's description says a
  subscription may be there already (`maybe already`), so that an agent does not subscribe again.
  `forge create {…, subscribe: false}` opens one without it.
- **Only a session**: a root, led or handed; never a child, nor an extension's agents (a
  review's pilot, its passes), which all have a parent.
- **In its own repository**: one opened on a workspace's branch subscribes that workspace's sessions
  only when it is in a repository the workspace holds and is not from a fork (GitHub's
  `isCrossRepository`, a Bitbucket source repository other than the destination): another
  repository's branch of the same name, or a fork's, subscribes nobody. The review's
  `auto_on_pull_request` reads it the same way.
- **A pull request the agent opens is its own**: the round that then sees it open does not take
  it for one opened another way, whether `create` subscribed or not. `forge create` records it in
  the store (`opened_pulls`, with the posts' records), so that it survives a restart;
  a round that sees the pull request open takes the record, once, and a record no round took in
  half an hour is dropped (a live read stored the pull request first, so no round will see it open),
  so that it never hides one opened by hand later. A `create` that fails leaves none. While a call
  reads or opens a pull request, the rounds also leave it to that call.

### A wake about failed checks is a summary

A wake weighs on the agent's context at every turn: with three failed jobs, each log inlined made
about 130 lines. The `checks` delivery says instead:

```
The checks ended: 1 passed, 3 failed.
- job-1 (2 min 5 s): error[E0425]: cannot find value `x1` in this scope
- job-2 (4 min 10 s): test login::form ... FAILED
- job-3 (6 min 15 s): no log: it is not a GitHub Actions job, see https://ci.example.com/builds/5
and 5 more failed, not listed.
The end of each failed job's log is in `forge` `show` of the pull request.
```

- **The failed jobs listed** are the first three (`events::LISTED`); the others are counted, not
  named, and their logs are not read. Whatever the number of jobs, a delivery is about a dozen
  lines.
- **A job's duration** is its check's start to its end (`1 h 2 min`, `2 min 5 s`, `45 s`), the
  start being the check's creation time when the forge gave it no start; none when it gave no
  time.
- **The line that says why** comes from the end of the job's log, as "Why a check failed" finds it
  (the failing command's output): the first line that has the word `error`, `failed` or
  `panicked` (whole words, in any case), else the last line. Passing lines are no candidate
  (`... ok`, `0 failed`, `Compiling thiserror`), nor is the runner's `##[error]Process completed
  with exit code N`, which says nothing of why. The line is cut at 160 characters, and masked as
  every line of a log is. A job whose log cannot be read says `no log:` and why, whole.
- **The line says first what kind of failure it was** ("What kind of failure it was" below), and
  the first line counts them apart: `The checks ended: 3 passed, 1 failed, 1 CI failure, 1 stopped.`
  (`failed` is the code's and the timeouts; the others are said only when there are some).
- **The details are `forge` `show`**, which gives the end of every failed job's log as before.
  The wake gives, under each failed job whose log was read, the same call that reads the whole
  log (`Read the whole log with forge {"action": "run_logs", …}.`, "The whole log" above).

### What kind of failure it was

An agent woken by "failed" went to open the run to learn that the runner had failed, not its
code. Each failed job's line says it, before any reason, in the same words for Bitbucket Cloud,
Bitbucket Data Center and GitHub, in the wake and in `forge` `show` (which gives no log of a job
that was stopped or timed out):

| It ended… | The line says |
|---|---|
| in the code (a step or a job failed; Bitbucket `FAILED`, GitHub `failure`, anything not below) | its error line, as before |
| in the CI itself (Bitbucket `ERROR` or a step in `ERROR`, a pipeline that ended outside any step; GitHub `startup_failure`, `action_required`) | `the CI failed, not the code: <what the forge says>`, then `; run it again (<the call>)` when there is a call the tool accepts (on Bitbucket, `, the whole pipeline: Bitbucket cannot run one step again` follows) |
| stopped (Bitbucket `STOPPED` or `CANCELLED`, GitHub `cancelled`) | `stopped, not failed`, then `, by <who>` when the forge says who |
| out of time (GitHub `timed_out`) | `timed out after <duration>` (`timed out` when the forge gave no times) |

- **Read from the check's own status first** (`item_checks.outcome`, the forge's word lowercased),
  which is all Bitbucket Data Center gives. **Bitbucket Cloud then refines it with the build**
  the log is read from (`bkt pipeline view`, then the API's own page of the pipeline for its `target`
  and who stopped it, which `bkt` leaves out): a failed status whose build has a step in `ERROR` is
  the CI's (`the step test ended in error`); one whose build has no failed step is the CI's too
  (`the pipeline #31 ended outside any step`), where it said `no log: the pipeline #31 has no
  failed step`; a stopped one says who when the pipeline does (`state.result.terminator.display_name`,
  **assumed** from Bitbucket's API, the maintainer checks it on his Bitbucket). The head counts
  the first listed jobs by what the build said, the others by their status.
- **`run it again` names a call only when the tool accepts it, and nothing otherwise** (never an
  action the tool refuses). Bitbucket runs a whole pipeline, never one step (`bkt` has no rerun, and the page's
  "Rerun failed steps" is not in the public API), so both its calls say `the whole pipeline:
  Bitbucket cannot run one step again`. On **Bitbucket Cloud** the call fits the pipeline that
  failed, read from the build's own `target`, and is named only when its state says it failed
  (`FAILED` or `ERROR`: `rerun` refuses a pipeline that did not): a **pull request's** pipeline
  (`pipeline_pullrequest_target`, or the `pull-requests` selector) is `forge {"action": "rerun",
  "repository": "api"}`; a **branch's or a custom** pipeline is `forge {"action": "run",
  "repository": "api", "pipeline": "<its selector as `forge pipelines` names it: default, custom:
  <name>, branches: <pattern>>", "branch": "<its ref_name>"}`, `rerun` being the wrong call for it
  (it runs the pull request's definition). A **tag's** pipeline, or one whose selector `run`
  refuses, gets none: `bkt pipeline run` starts a branch run. `forge` `step` is refused there
  ("The CI family"). On **GitHub** it is
  `forge {"action": "step", "repository": "api", "run": 900, "step": "2", "do": "rerun"}`, named when
  the check's link names a run and a job and `gh run view` says the run holds that job (a job that
  never started has none, and `step` refuses it): one more read for each such job. **Bitbucket
  Data Center** has no pipeline to run, so nothing is named.
- **Not the code, not read**: a GitHub job that was stopped, timed out or failed to start has no
  failing command, so its log is not asked for.

## What Flottille posts is recorded

What an agent posts goes out through the user's own `gh`, `bkt` and `acli`, so it appears under
the user's name, in front of their colleagues. **Nothing of Flottille is added to it**: no marker,
no footer, on GitHub, Bitbucket (Cloud and Data Center) and Jira. Every body and comment Flottille
posts for an agent (`forge` `create` body, `comment`, `edit` body, `close` and `reopen` comment;
`tickets` `create`, `comment` and `edit` body) goes out as the agent wrote it. A `forge edit` or
`tickets edit` that changes only the title posts no text and records none.

Flottille knows its own posts by what it records when the forge or the tracker took them. The
store keeps, for each post that succeeded: the project, the forge or tracker (`github`,
`bitbucket`, `jira`), the repository (the repository's path in the project for a pull request, the
tracker's repository for a GitHub issue, none for Jira), the pull request's number or the ticket's
key, whether it is a `comment` or the item's own `body` (its description), the comment's id when
the forge answered one, a hash of the text and the time. A post that failed is not recorded. A
change an agent's tool made (a closing, a reopening, a status, the assignees put on or taken off,
a merge, a draft made ready) is recorded the same way, once the forge or the tracker took it, as a
post of kind `change`: its text is what changed (`state:closed`, `merged`, `assignees:+maya`), with
the agent and the time, so that a round says the change was an agent's (`docs/items.md`, "Who did
it"). The
record survives a restart of the daemon, and reading a comment back asks the forge nothing more
than it did.

What the three tools answer to a write decides what identifies the comment:

| Write | Answers | Recorded |
|---|---|---|
| `gh pr comment`, `gh issue comment` | the comment's link, `…#issuecomment-<id>` | the id |
| `gh pr create`, `gh issue create` | the item's link | the item: a `body` |
| `gh pr edit`, `gh issue edit` (with a body) | the item's link | the item: a `body` |
| `gh pr close`, `gh pr reopen` (with a comment) | nothing that names the comment | the text's hash |
| `bkt pr comment`, `bkt pr decline` (with a comment) | `✓ Commented on pull request #N`, nothing that names the comment | the text's hash |
| `bkt pr create`, `bkt pr edit` (with a body) | the pull request's number | the item: a `body` |
| `acli jira workitem comment create` | nothing read (`--json` is not asked) | the id of the newest comment of its words that no record holds, read from the work item right after the post; the text's hash alone when that read fails |
| `acli jira workitem create`, `edit` (with a body) | the work item's key | the item: a `body` |

A comment read back is known as an agent's by its record:

- with the id the forge gave it, when the record has one (GitHub, Jira): the same words under
  another id are a person's;
- else by the hash of its text, and a hash record is **one comment's**: the first comment of those
  words that was not written before the post (the comments are taken oldest first, by the time the
  forge gives: GitHub's `createdAt`, Bitbucket Cloud's `created_on`, Data Center's `createdDate`).
  A person's same words, before it or after it, stay a person's. A comment older than the record
  by more than five minutes (the clocks differ) is not it. Where a read gives no time the first of the
  words is taken: Jira's `created` (`2026-10-01T12:00:00.000+0000`) is not read as a time, so for
  Jira the post claims the first comment of its words.

Only a record that holds a comment's id lets an agent edit or delete that comment (`tickets
comment_edit`, `comment_delete`, `docs/tickets.md`): words alone never do, a person may write the
same. An edit replaces the record of the id with the new words; a delete drops it.

The hash is of the text as a read gives it: masked (the secrets of a text are masked on every
read, the record hashes the masked text too), whitespace one space, only the first 500 characters
counting, and the markdown a tracker rewrites gone: code fences, `*` and `` ` `` marks, heading
marks, list bullets and numbers. What is recorded for a Jira post is the text after the round trip
(Markdown to Atlassian's format and back, `tickets.md`, "Jira's text"), the text a read gives, so
the same words found again are still found, whatever the markup. What the hash does not see: any
rewriting of the words themselves by Jira (a mention, a smart link); such a comment is shown as a
person's.

Bitbucket's closing comment is the same record: Cloud's reason a pull request was declined with
and Data Center's comment of the closer are matched as any comment, the reason by its hash, the
comment by the id it shares with the one among the comments.

The limit of the hash: the user's own comment, written under the same account, that says exactly
what an agent posted, and was written after it and before the agent's own is read, can be taken
for the agent's, the agent's then being the person's. A comment read back in the instant between
the forge taking it and the daemon recording it (milliseconds) is a person's for that read. A
person's comment that ends with the old marker below is taken for an agent's. Both are accepted.

An item's own text is known by the item and by its words: a ticket whose description an agent
created or edited is `description_by_agent` while it still reads as the agent left it; a person
editing it afterwards makes it the person's.

It is how a text read back is told from a person's:

- `from: people` leaves out a comment known as an agent's;
- a delivery, `forge show` and `tickets show` say `(posted by an agent)` after the author of such a
  comment.

**The old mark is still read.** Before the record, Flottille ended its posts with a line of its
own, `<!-- flottille -->` on GitHub and Bitbucket and the visible `— posted by a Flottille agent`
on Jira. A comment or a description that still ends with either is an agent's, and shown without
it, so that the history posted before keeps reading right. Nothing writes it any more.

## Tickets

The issues of GitHub and Jira, linked to a workspace and read the same way (the user's own command
line, spawned without a shell, nothing written, everything masked), are in
[`tickets.md`](tickets.md). Its `#123` reads through the `gh` described here, and the agent's
`tickets` sits beside `forge`.

## Tests

Tests never call GitHub nor Bitbucket nor use anyone's sign-in: a fake `gh`
(`crates/flottille-fake-gh`) and a fake `bkt` (`crates/flottille-fake-bkt`), first on the `PATH` of
the test's daemon, answer from a script and record every call, and the repositories are throwaway
ones whose `origin` is set to a GitHub or Bitbucket URL after their workspace is made. A fake `ssh`,
a script first on the same `PATH`, resolves the SSH aliases a test names and serves git's pushes
from the throwaway bare repositories, so that no test reads the user's SSH configuration. The fake
`bkt` answers in the shapes of the table above, needs `--context` and the repository's flags as
the real one does, and is itself tested (`crates/flottille-fake-bkt/tests`).

The timing scenarios make the fakes slow: `read_delay_ms` makes every read of the fake `bkt` (and of
the fake `gh`) wait that long, `view_delay_ms` a view of the fake `acli`, and the fake `bkt` records
the millisecond each call started at, so that a test sees which reads ran together without
depending on how loaded the machine is; the time it checks has a wide margin. A write cut off is
played by `cut` in the script of the three (`crates/flottille-fake-gh/src/cut.rs`): the fake does the
write and never answers (`crates/flottille/tests/cut_writes.rs`).

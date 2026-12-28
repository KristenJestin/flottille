# Workspaces

A workspace is the place one piece of work happens: one git worktree per repository it takes, all
on one branch (the one git says: "The branch"), in one folder, prepared in the background by the project's setup
(`docs/projects.md`) and removed only when nothing in it would be lost. It follows
`docs/reference/hemera.md` §6, with the additions of `docs/design.md` §6.2 that the
multi-repository case (`docs/reference/multi-repo-case.md`) needs.

## Commands

| Command | |
|---|---|
| `flottille workspace create <project> <name> [--repositories a,b] [--branch <branch>] [--base <repository>=<branch>] [--offline] [--step <label>]… [--no-steps]` | Makes the worktrees and answers; the rest of the setup goes on in the background, the steps chosen alone (`docs/projects.md`, "The setup"). Fails when the preparation already failed. |
| `flottille workspace list [<project>]` | The workspaces with their state. |
| `flottille workspace show <project> <name>` | Its repositories, their bases, and each step with its state; a failure with its last lines. |
| `flottille workspace ticket <project> <name> <ticket>` | Links it to a ticket (`#123` or a Jira key), or to none with `--clear` (`docs/tickets.md`). `create` takes `--ticket` too. |
| `flottille workspace prepare <project> <name>` | Resumes a preparation, from the step that failed. |
| `flottille workspace remove <project> <name>` | Removes it when all its work is committed and pushed, or integrated into another local branch, then deletes its local branches whose work has landed, never a remote one. Never forced: only the user's answer to an agent's request discards work ("Removal"). |

All of them take `--json` and print what the daemon answered (`docs/protocol.md`).

## Where it is

The folder is `<workspaces root>/<name>` (the root is the project's own, else the user's default,
else `$XDG_DATA_HOME/flottille/workspaces/<project>`: `docs/projects.md`, "Where the workspaces go"; a workspace keeps the
folder it was made in whatever they become), and each repository's worktree is at the repository's path in
it: `api` at `<folder>/api`, `libs/core` at `<folder>/libs/core`. The root repository `.` is the
folder itself, so the workspace looks like the project folder: a command, a path in the
instructions or a relative link written for the main checkout works the same in a workspace. That
is why the root repository's worktree is made first, and the others inside it (the root repository
ignores them, as it does in the main checkout). A workspace that does not take the root
repository has a plain folder there.

A project's folder may be moved: once `folder` is edited in its file and `git worktree repair` is run
in its repositories, its workspaces go on, prepared, read and removed from the folder the project
has now. A copy not repaired yet is refused, and kept, the message saying where to run it. A repository
cloned again instead keeps its older copies on the checkout they were made from, each repository on
its own; when that one is gone, or does not answer, the folder of now is used, and the removal
keeps a branch there that nothing says is the workspace's.

The name is 1 to 64 letters, digits, dots, dashes or underscores, starting with a letter or a
digit, and is not `main`: `main` names the project folder where a session for the user is
started (`agent_launch` with `root`, `"workspace": "main"`, `docs/tools.md`, "Sessions for the
user"), so creating a workspace under it is refused from the agent's `workspace create`, the
command line, the window and the protocol alike (`main is reserved: it names the project folder,
where a session works without a workspace; choose another name for the workspace`). A project
that holds a workspace named `main`, made before the name was reserved, keeps it, with no
migration: there `"workspace": "main"` names that workspace, as before, and the card says `the
workspace main`. The branch is `<branch prefix>/<name>` unless `--branch` gives one, and the name
alone when the project's branch prefix is empty (`docs/projects.md`); `git check-ref-format
--branch` must accept it as it is. A repository that names its branches after tickets
(`fix/ABC-12-login`) is followed by naming the branch: the agent's `workspace create` says to give
`branch` when the repository has a naming convention (its `AGENTS.md`, `CONTRIBUTING`, or the
branches it already has), with the ticket's key when the workspace has a ticket; the default is
the fallback. A session started in a new workspace (`agent_launch` with `new_workspace`) names it
the same way, with `branch` (and says in `base` where it starts, each time: `docs/tools.md`, "Where
a session starts"): its card says the branch, and that is
the branch made. When the project has a branch format (`docs/projects.md`), a branch the workspace
starts must match it, named or the default, or creation is refused naming the pattern; a branch
every repository resumes is taken as it is. Creation is refused when the project has a workspace of that
name, when the folder exists, when the daemon cannot make the workspaces folder or write in it
(`/srv/nowhere/app: permission denied`, checked before any fetch, nothing recorded; the session
that asked says it), or when the branch is checked out in a checkout of one of the
repositories, the main one or another worktree (`the branch feature/x is checked out in <folder>
for web: …`, naming it).

**To resume a branch, name it.** A branch that already exists in a repository is checked out in
its worktree instead of being started: the repository's own (`git worktree add <folder> <branch>`),
or, when only its remote has it (`git ls-remote --heads`, then fetched into its tracking ref; as
last fetched when offline or when the remote cannot be listed), a local branch tracking the
remote's (`git worktree add --track -b <branch> <folder> <remote>/<branch>`). The other
repositories start it from their base. The base of a repository that resumed its branch is only
what the branch is compared against (commits ahead, the pull request's target), never where it
starts. Only a branch named is resumed: under the default name, a branch the repository already has
is a leftover of an earlier workspace, and creation is refused (`the branch app/login already exists
in web: choose another name or branch`). A resumed branch was there before the workspace: removing
the workspace never deletes it.

## The branch

The branch of a repository is the one its worktree is on now (`git symbolic-ref --short HEAD`),
not the one recorded when the workspace was made: an agent or the user may `git switch` in it.
Every place that uses it reads it there: `workspace.show`, the pull requests read and written
(`docs/forges.md`), and the removal's checks. When every worktree made is on one branch other than
the recorded one, the record takes it and `workspace.changed` says so (`docs/events.md`), so the
window and `workspace list` show it; repositories on different branches leave the record as it
is, and each is read and written for its own. To work on another branch in a workspace, switch
with git: the workspace follows. A repository on no branch (a detached HEAD) is read for the
recorded branch, and `forge` `create` refuses it (`refused: <repository> is on no branch (detached
at <hash>): switch to a branch first`).

### Renaming the branch

An agent that made a workspace on a branch which does not follow the repository's convention
(`fix/ABC-12-login`) renames it before the first push: `workspace` `rename_branch {branch,
repository?}` (`docs/tools.md`, "The workspace"; `workspace.rename_branch`, `docs/protocol.md`).
It runs `git branch -m` in the worktree of `repository`, or of each repository of the workspace,
and the record follows as for a `git switch` (`workspace.changed`); the window's rail says the new
name, fading in. It is all or none, refused before anything is renamed when:

- the workspace is being prepared;
- the new name does not match the project's branch format (`docs/projects.md`), naming it;
- the new name is not one `git check-ref-format --branch` accepts, is the branch a worktree is on
  already, exists in a repository, or is checked out in a checkout of one (the main one or
  another worktree);
- a repository's branch was **resumed** by the workspace: it was the user's before it;
- a repository's branch was **pushed**: a remote has it (its tracking ref as last fetched, or what
  the remote lists; a remote that cannot be listed is taken for not having it), or it has a pull
  request (any state): renaming would leave the remote branch or the pull request on the old
  name;
- a worktree is on no branch.

Each refusal names the repository and says which of these it is. Renaming in one repository of
several leaves the record as it is: the repositories are on different branches.

## The repositories it takes

The project's default set (`default_repositories`, all of them unless the file says otherwise),
or `--repositories`. They come in dependency order, leaves first, with the root repository first
of all.

The window's New workspace form offers the same: a row per repository of the project, taken or
not (the default set taken, at least one stays taken), with the base branch it starts from (its
rule when the field is left empty, which the field says; `--base`), a branch field (`<branch
prefix>/<name>`, or the name alone without a prefix, when empty; "To resume a branch, name it."), the offline switch (`--offline`), and the optional ticket, previewed
as it is typed (`docs/tickets.md`). The agent's `workspace create` takes `repositories` the same
way, each repository on its rule, and `base` as `--base` does: `{"<repository>": "<branch>"}`, or a
string for every repository taken. `agent_launch` with `new_workspace` requires `base`, which also
takes `"base branch"` and `"as it is"` (`docs/tools.md`, "Where a session starts"): with the latter
the base of a repository is the branch and the commit of the place it is taken from, whose
uncommitted work, a snapshot made as one that goes to another machine is (`docs/remote.md`, "What
travels"), is laid once on the worktree as uncommitted changes: a laying cut by a stop is done again when the
preparation goes on, unless something else was written there since. The snapshot of a launch cut
before its workspace was made goes at the next start of the daemon.

## The base of each branch

For each repository, before anything is written, the base rule (`base = ["develop", "main"]`), or
the one branch chosen for it (`--base`, the form's base field), is read against the remote:

1. `git ls-remote --heads` lists the remote's branches;
2. every branch of the rule that is there is fetched into its tracking ref
   (`+refs/heads/<b>:refs/remotes/<remote>/<b>`), touching no local branch and no checkout of the
   user's;
3. the first one of the rule is the base, at the commit its tracking ref now holds.

**A fetch is never a requirement.** When the repository has no such remote, when listing or
fetching it fails (a network down, an address that leads nowhere), or when none of the rule's
branches is on it, the base is the first branch of the rule the repository has itself
(`refs/heads/<b>`), as it is, and the creation says why in one line, the base's `note`: `no remote
origin: started from the local main`. When the listing or the fetch fails, the same lookup as
`--offline` comes first (the first branch of the rule with a tracking ref, as last fetched), then
the local branches: `origin could not be fetched (<git's reason>): started from origin/develop as
last fetched`, `…: started from the local main`. The CLI prints it on the repository's line, the agent's `workspace create`
says it, and the window shows it under the repository on the workspace's card and in the rail. A
stale cache once based a branch on `main` instead of `develop`: the line is there so that a base
taken without a fetch is never silent. Only a repository with none of its base branches, on the
remote or of its own, is refused; when the branch is one chosen (`--base`, the agent's `base`), the
refusal says so and names the base rule of the repository, the branches to choose from. What a
pull request of the workspace targets by default is this base. It moves only when the forge says where the pull request goes
(`docs/forges.md`, "A workspace's base").

With `--offline`, nothing is fetched: the first branch of the rule that has a tracking ref is the
base, as it is, and its age is said (from git's reflog of the tracking ref; unknown when git kept
none); with no tracking ref at all, the local branch, as above.

## Preparation

The steps are, in order: one `worktree` step per repository, then the setup as it is at creation,
a step `for_each_repository` expanded into one step per repository. A step the creation did not
choose (`docs/projects.md`, "The setup") is snapshotted `skipped`, every place of it: it is listed,
and never run, by a preparation or by `workspace prepare`. The setup and the project's
variables are **snapshotted** in the store: editing the project's file later never changes the
steps of a workspace that exists.

What a task's step needs is read when it plays, but only the services read when the workspace was
made (those the card said, for an agent's) are started, as they were then: one edited, added or, for
an agent's call that found it up, stopped since is not started, and the step fails naming it. One
that is up is not started, and compares nothing.

`workspace create` answers once the worktree steps are done (or one failed); the other steps go on
in the background, one preparation at a time for a workspace. Each step goes `pending`, `running`,
then `done`, `skipped` (its repository is not in the workspace, or the creation left it out) or `failed`, every change an event
(`docs/events.md`). The first failure stops the preparation and keeps everything done before it;
the step keeps what it was doing and the last 40 lines of its output (at most 8000 characters; its
whole output, up to 64 KiB, is read with `workspace.step_output`),
masked for secrets (the values of variables whose name holds `TOKEN`, `SECRET`, `PASS`,
`CREDENTIAL`, `KEY` or `AUTH`, the longest first; private key blocks (PEM, PGP, SSH2, PuTTY), or,
without an end line, what looks like a part of the key after the header, the prose that follows
kept; the `user:password` of a URL; JWTs and the tokens of the usual forges, registries and providers). A workspace is
`preparing`, `failed` or `ready`.

| Step | |
|---|---|
| `worktree` | git's record of a copy at that very folder is forgotten, when it was removed by hand (never `git worktree prune`, which forgets every worktree of a disk that is away), then `git worktree add -b <branch> <folder> <base commit>`, or `git worktree add <folder> <branch>` when the branch exists (resumed, or made by an earlier attempt), or `git worktree add --track -b <branch> <folder> <remote>/<branch>` when only the remote had it. Done at once when the worktree is there. |
| `copy` | Copies what the globs match in the main checkout's repository, a folder with what it holds, never over anything already there (`create_new`). A glob matching nothing copies nothing. |
| `link` | A symbolic link to the main checkout's entry, unless something is there already. A missing entry fails the step. |
| `root_entries` | A link to each top-level entry of the project folder that is neither a repository nor holds one, nor `.git` nor `.gitignore` (linking those makes git see the workspace folder as the root repository's checkout with every file deleted), nor holds the workspace, nor is there already. |
| `run` | One line, split without a shell, its words filled, spawned in its repository's worktree (or the workspace folder) with the workspace's environment, in a process group of its own. It ends when its process does: what it left in the background is killed with the group. Past its time limit (`time_limit`, or the project's `run_time_limit`, 30 min by default) the group is killed and the step fails with its last lines and `it was stopped after N s`. A non-zero exit fails the step with its output, or with `it ended with exit N` when it wrote nothing. |

Copies and links are Flottille's own actions, done for the setup the user wrote; they never go
through the agents' gate.

### How long it took

A workspace's making is a measure before it is anything else: every part of it is timed, and
nothing is reordered, skipped, cached or made parallel because of it.

- **Per repository, the fetch**: from the listing of the remote's branches to the end of the fetch
  (`git ls-remote --heads`, then `git fetch`), kept in the repository's base as `fetch`: when it
  started, how long it took and its outcome (`fetched`, or `failed` when the remote could not be
  listed or fetched or held none of the base branches, the base's `note` then saying where it
  started from). A creation `--offline`, or from a repository with no remote, reached nothing and
  has none. It is taken before the workspace exists, so it is written with the workspace.
- **Per step, its own time**: the `worktree` step of each repository (`git worktree add`), each
  `copy`, `link`, `root_entries` and `run`, kept with the step's state in its `duration_ms`, with
  `started_at` for when it began. It runs from the moment the step is marked `running`, so what it
  waits for first (the services a task needs, the agent folders put back after) is part of what it
  costs. A failed step is timed too; a step put back to pending forgets its duration with its
  state, and is timed again when it runs again.
- **The total, from the request to ready**: `total_ms` in `workspace.show`, from the workspace's
  creation (`created_at` is the time of the request, before the fetches) to the end of its
  preparation (`ready_at`). A preparation resumed after a failure counts the wait.

The durations of the parts come from a monotonic clock (`Instant`), which a change of the machine's
clock cannot bend; the timestamps beside them (`started_at`, `ended_at`, `created_at`, `ready_at`)
are the wall clock's, and so is the total, which has to span a restart of the daemon.

A fetch that failed is said to have failed (`failed after 3.0 s`), never to have reached the
remote; the listing and the fetch are one measure, so a failure is not named for one of them.

They are said where the steps are: `workspace show` (`pnpm install · 1 min 42 s`, and `Ready in
2 min 10 s, from the request.`), the `workspace` tool's `show`, the `workspace.ready` event (the
total and the three slowest parts, fetches included) and the window: the setup lines of a workspace
being prepared say each step's time (one done its duration, one running its time so far, ticking
only while it runs). Once it is ready, the setup block folds away and the line under its name says
`ready in 4.2s`, which comes in with its separator as the last step ends; under it a folded line,
`How long it took`, unfolds the fetch of each repository and every step, the checkouts included,
each with its duration. The window says durations as it
does elsewhere (`0.4s`, `38s`, `4m`).

### Resuming

`workspace prepare`:

- puts the `failed` and `running` steps back to `pending`, forgetting their failure;
- puts back a `done` step whose result is gone from the disk: no `.git` for a worktree, something
  left to copy, nothing at a link's place, an entry left to link;
- **never runs a `done` run again**;
- takes the services its task steps need as they are now, which the card of an agent's call says;
- writes `workspace.resumed` with how many steps were redone and retried, then goes on in the
  background.

When the daemon starts, every workspace still `preparing` goes on by itself. A failed one waits
for the user.

### At a glance

`workspace.show` says, for each repository, the branch its worktree is on, its commits ahead of
its base and its files not committed (`docs/protocol.md`). The window shows them with the setup
steps played in it (`setup 2/3`), one line per repository, on the workspace's card of the project
page and in the Workspace section of a session's rail: `app/login · 2 ahead of develop · 3
uncommitted · setup 2/3`, and under it the base's `note` when it started from a local branch.

What the setup put in a worktree is not the user's work: a file a `copy` step wrote, while it is
still byte for byte the main checkout's, counts in neither the lines changed nor the files not
committed, so that a fresh workspace reads `0 uncommitted`. Edited since, it is a change again.
(Removal still refuses a worktree holding such a file: it is not committed.)

## Templates and the environment

The words of a `run` line and the project's variables are templates:

| Name | |
|---|---|
| `{workspace}` | The workspace's name. |
| `{workspace.path}` | Its folder, absolute. |
| `{project}` | The project's name. |
| `{branch}` | The workspace's branch. |
| `{repository}` | The path of the repository the command runs in, `.` for the workspace folder. |

`{{` and `}}` are a literal brace; any other name is refused when the project's file is read.

A command run in a workspace gets the daemon's environment, then the project's variables filled
for it, then the workspace's own (none can be set yet), each overriding the one before. A `PATH`
variable is put in front of the `PATH` before it, never in its place. This replaces an `.envrc`:
for example `PACKAGE_STORE = "{workspace.path}/.store"`, `COMPOSE_PROJECT_NAME = "app-{workspace}"`
and `PATH = "{workspace.path}/.bin"` give each workspace its own package store, its own container
stack and its own wrappers, whatever folder a command runs in.

A setup's `run` line runs what the repositories hold, which an agent may have written (a
`postinstall` script on a branch it pushed): it gets the environment of a run and is kept from
what a run is kept from (`docs/tools.md`, "Tasks and runs", and `docs/vault.md`, "The runtime
folder"). So it finds no forge login: a setup that fetches private dependencies through a forge
command line's sign-in (`gh`'s credential helper) fails, and one over SSH or with a registry's own
token in the daemon's environment works.

### A line, without a shell

Flottille never hands a line to a shell. It is split into words on whitespace; a quoted part
(`'…'` or `"…"`) is kept whole and its quotes dropped; a backslash is an ordinary character. The
first word is the program, found on the `PATH`. What a shell would read differently is refused:

- outside single quotes: a new line, `|`, `||`, `&`, `&&`, `;`, a backtick, a redirection (`>`,
  `>>`, `<`, `<<`, `2>&1`…), `$(`, `${`, `$VAR`;
- outside any quotes: `*`, `?`, a leading `~`, a `[…]` pattern.

The refusal reads: `Flottille runs a command without a shell, and “T” is shell syntax: put it in a
script of the repository and run the script.` The same rules will hold for the commands agents run.

## Removal

Refused while the workspace is being prepared or removed, the refusal saying which, and while
something works in it (`docs/design.md` §5.1): an agent not ended or a command run still running,
each named (`the workspace login of project app is not removed, nothing was touched: the agent
1a2b3c4d5e6f works in it; they end first`); it is checked again once the checks below are done,
before anything is touched. From its start to its end the removal holds the workspace: no agent
starts in it (`workspace login of project app is being removed: wait until it is done`), nor a
preparation. A folder still being deleted after 30 min is said (`the removal of the workspace login of
project app has begun and goes on: …`), and the workspace is held until that ends: the removal is then
finished with nothing more to ask, the workspace forgotten and its agent in `main`. When that end
fails, the workspace stays listed and can be removed again, and the agent that asked is told (a
`workspace-removal` delivery), or the user when none did or it has ended (a notification). A removal a
daemon that stops cuts once files go is finished when it starts again, the workspace held from its
start: but when something was put in it since the removal was checked (an old date hides nothing: the change of
the inode is read too), nothing more is deleted, and
it is told the same way. So is a folder that does not answer then (after 30 s; its workspace is let
go) or is still being deleted after 30 min (it goes on, its workspace held until it ends). A folder whose
parent is not there, or is on another disk than it was, is not taken for gone: its disk is not mounted, so
the removal waits, its workspace held, and goes on by itself when the disk is back. The user is told once
(a notification: they alone can mount it), and the agent that asked too; one that removed its own workspace
works in `main` from then on. **Removing it again ends the wait**, from the command line, the window or
an agent, and so does removing its project: the workspace is forgotten as if its folder were gone, its branches are
kept, and the answer says where its files stay if the disk comes back. A disk is known by its number or, that
one changing with each mount, by the parent folder itself (its inode, and its creation date where the
disk gives one). A folder there that is not the one the removal began with is kept, and said. While
something is mounted in the workspace's folder, whenever it was, no removal deletes anything of it: it is refused,
naming the mount. A removal asked again when the disk is back since the last look forgets nothing: it says that
the removal goes on. A command run that
was allowed before the removal and starts during it is refused, looked at just before it starts.
Then nothing is touched unless:

- in each worktree made, `git status` shows no changed nor untracked file (`<file> holds work that
  is not committed`); the links Flottille made and the worktrees standing inside the root one are
  not work;
- in each worktree made, `git log HEAD --not --remotes` shows no commit (`<repository> has commits
  on no remote, kept on its branch <branch> (<n> commits): <hash> <subject>, …`, the branch it is on now, or `on no
  branch (detached at <hash>)`); in a repository with no remote at
  all, no commit is on no other branch (`git log HEAD --not --exclude=<branch> --branches`:
  `<repository> has commits on no other branch, kept on its branch <branch> (<n> commits): …`), since its work stays
  on its own branches. When the worktree is on another branch than the recorded one and the
  recorded one is still a local branch, it is checked the same way; Commits on no remote are no loss when the repository's forge says the
  branch's pull request is merged and every one of them is in the commit it merged (its head, as
  the forge gives it: GitHub's `headRefOid`, Bitbucket's source commit): a squash-merged branch
  whose remote branch the forge deleted and a fetch pruned. The recorded branch, left by a `git
  switch`, is asked about the same way (#2626); a merged commit the clone does not have (the branch was
  brought up to date on the forge before its merge) is fetched first, for 10 s at most, and one that
  cannot be still refuses. Commits on no remote are no loss
  either when another local branch of the repository holds them: the branch is **integrated**,
  merged into or contained in that branch (`git merge-base --is-ancestor HEAD <branch>`, for
  each local branch but its own, by full ref name, and but a symbolic ref, which may point at its
  own). Any local branch counts, even one never pushed: that branch keeps the commits. Removals
  delete branches one at a time, so that two branches holding the same commits are never both
  deleted, each counted as kept in the other. A commit made after, a pull request not merged, a forge that
  cannot be read or none declared still refuse; uncommitted files refuse, integrated or not;
- outside the worktrees made, the workspace folder holds nothing but the links Flottille made and
  folders holding nothing else (`<path> is in no repository`): no `git status` sees a file written in
  the folder of a workspace that does not take the root repository, nor in a repository folder
  whose `.git` is gone, and removing the folder would take it.

Every problem is named in one refusal. Otherwise, the teardown steps chosen run first, in order,
while the workspace is all there (`docs/projects.md`, "The teardown"): one that fails is said and
the removal goes on, unless it blocks, which keeps the workspace, nothing of it touched, and names
the step with the end of its output. The checks above are then made again, and what a step left
in the workspace refuses it the same way, unless the user's answer said to discard what would be
lost. Then the links Flottille made are removed, then each
worktree, the deepest first, with `git worktree remove` (`--force` only for a repository of its own
read again to hold nothing, below), then git's own record
of each, and no other, if one is left; the folder is removed (links as links, never followed); Flottille checks the folder is gone
and that `git worktree list` no longer lists it, then forgets the workspace.

Then, in each repository, the workspace's **local** branch is deleted once its work has landed
(`git branch -D`, since `-d` refuses a squash merge), and kept otherwise; the answer says each one
and why (`docs/protocol.md`, `workspace.remove`):

- it holds no commit of its own: every commit of it is in its base (`git merge-base
  --is-ancestor`), and the forge is not asked;
- or it is contained in another local branch (`git merge-base --is-ancestor`), its work
  integrated there: `it is integrated into <branch>`;
- or the repository's forge says its pull request is merged (a squash merge included, whose
  commits git never finds in the base), and each of its commits is on a remote or in the commit
  the pull request merged: a commit made after the merge and never pushed keeps it.

Anything else keeps it, said: its pull request open, a draft or closed, none, no forge declared,
or a forge that cannot be read (Flottille never deletes on a guess). **The remote branch is never
deleted**, nor anything asked of the forge but the pull request's state. Work that is pushed but
not merged is not lost by the removal: the workspace is removed and its branch kept.

A root agent removes a workspace the same way, with `workspace` `remove`, which follows the
session's mode as any write: held for the user in Ask, judged in Auto, done in Full. Work that
would be lost holds it for the user in every mode, never judged, its card saying what would be lost (`docs/tools.md`, "The workspace"); the one it works in
too, once its work is done ("Its own workspace", below). What would be lost refuses it unless the user's answer said to discard it, and the losses
(said short: "What a removal says it would lose") are still those of the card and the workspace's state still the one read when it was asked
(its digest, as `project.removal` reads it, kept with the request; a file written into since changes it, and a state
that could not be read then is never forced): then nothing is checked for loss, each worktree is removed with `git worktree remove --force`, and the folder
with what it held. Its landed branches are then deleted as above, and the others kept, which its
answer says. It is refused, nothing touched, while the
workspace is in use outside the agent's tree (`docs/design.md` §5.1): an agent of another tree not
ended that works in it, or a command run of another tree still running in it, each named; the
tree's own command runs are no obstacle, nor its agents that ended; its other agents not ended
are.

### What a removal says it would lose

The losses are said in the order that matters, wherever they are said (a refusal, a card, the removal
of a project; #2217), for all the repositories together: the commits that are nowhere else, of each
branch (`kept on its branch <branch>`: the removal leaves that branch, so they are saved there alone,
and only those on no branch are lost), and what each repository of its own standing in the workspace
holds that is nowhere else (below); the tracked files changed, one by one up to 20 of a
repository and past them by folder at the top (`src/: 42 files hold work that is not committed`); then
what git does not track, a folder it tracks nothing of being one line, as `git status` says it
(`target-x/: 14,264 files hold work that is not committed`); then what is in no repository. The list
is kept whole, up to 2,000 lines of files and 1,000 commits of a branch, then how many more there are;
a card shows its first lines and how many it leaves out, **Show all** giving the rest. The workspace's digest
still covers every file, those in no repository by their size, time and, when small, content, and the
files of a repository standing in the workspace: one
written into or replaced since the card refuses the discard, whatever the lines say. A removal that
waits while Flottille is updated has its card said again in the new words before it can be allowed
(`approval.reworded`), as long as its workspace is as it was (for a card made
before #2217, which named each file that is in no repository, as long as these are the same files). An
answer names the words it answers: one given to the old card discards nothing.

**A repository of its own** (a submodule, a library a build cloned: untracked, ignored by the project,
linked by it, or beside the copies) is looked for in the folders, and read before it is called a loss
(#2328). With nothing of its own, it goes with the rest and nothing is asked: every commit of its
`HEAD`, its branches, its tags and its stash, and each one `HEAD` or a branch was on (their logs: a
commit left behind by `git submodule update` is there alone), is on one of its remote-tracking refs, no file is changed
or staged, and none is there that it neither tracks nor ignores. Else what it holds is said as the
project's own is, in the same list: `vendor/kit/ has commits on no remote (2 commits): …` (a card says
`vendor/kit/ · 2 commits on no remote`, among what is lost for good: its branches go with it), and
`vendor/kit/src/a.c holds work that is not committed`. The commit the project linked there before the
workspace was made is not its work; a submodule moved to another commit is a change of the project,
said as one. A repository in such a repository is looked at the same way.

Its settings may name a program, so no git runs under them. Git is given a git folder of Flottille's
own, temporary, with its own settings and none of the user's, the repository's objects and its files;
its refs, their logs, its index, its `shallow` and its `info/exclude` are read as data and laid there,
and the addresses of its remotes are parsed from a copy of its settings. No filter
runs either: a file that Git LFS or another filter converts reads as changed.

What cannot be known stays a loss, whole (`vendor/kit/ is a repository of its own, which goes whole,
its commits with it`): a repository with no remote-tracking ref, one with a remote that is in the
workspace too or at a path that is not there, one in the middle of an operation (a rebase, a merge, a
cherry-pick, a bisect: what it set aside is on no ref), a bare one, a broken one, one whose
objects or git folder are elsewhere (`objects/info/alternates`), one other worktrees are made of, one
whose refs are not files (`reftable`), one around the copies, at the workspace's own folder too
(`./`), a submodule taken out of the files whose commits stay in the copy's git folder, and those not
read within a minute, all together (2 seconds for the confirmation that ends a session). A folder that cannot be read stops the removal, which names it.
Git refuses to remove a copy such a repository stands in: Flottille reads the copy and the
repository again right before, then removes it with `--force`.

### Its own workspace

A root removes the workspace it works in when its work is done (a child removes none), under the
session's mode as any other removal: in Full, with nothing to lose, it is done at once. Its card,
when it is held, says, besides what would be lost, the commands of its tree running in it that
are stopped (`Stop the commands of this session running in it: pnpm dev:api, pnpm dev:front`) and
that the session then goes on in the project's folder. Once it is allowed (by the user, the judge
or Full), in this order:

1. what the removal of any workspace refuses, nothing touched: another agent not ended works in
   it, of the tree or not, or a command run of another tree runs there; it is being prepared;
2. the tree's command runs in it are stopped, as `run.stop` stops one;
3. the checks and the removal above: refused while something would be lost, unless the answer
   said to discard it; the use of 1 is checked again once these checks are done, before
   anything is touched;
4. in the one store write that forgets the workspace, the agent's place becomes the project's
   folder (`main`), its instructions saying so for its next process, with `workspace.removed`
   and `agent.moved` (`docs/events.md`); its running session's grant works in `main` at once;
   the requests it made that still wait for an answer are cancelled in that write
   (`approval.cancelled`: their cards leave the window), since they were asked in the workspace
   and would otherwise be done in `main`, and each is answered to the agent: `Request #12 (run)
   was not run: you moved from the workspace login to the project's folder (main); ask again if
   it is still needed.`;
5. the answer tells the agent: `The workspace login is removed; you now work in the project's
   folder (main), <folder>`.

From 1 to its end, the session starts nothing in the workspace: its `run`, `agent_launch`,
`fs_write` and `fs_edit` are refused (`refused: the workspace login is being removed: wait until it
is done`), and a request of these the user allows meanwhile is not executed. A request keeps the place its agent asked it in (`main`, or
`workspace <name>`): one that a slow judgement brings back after the move is refused, and one
allowed once its agent works elsewhere is not run (`not run: asked in the workspace login, which
you have left; ask again if it is still needed`). The user's
answer holds to what the card said would be lost, not to the commands it named: one that ended,
or started, between the card and the answer loses nothing, and is no reason to ask again.

A refusal at 1 or 3 leaves the session in its workspace (its commands stopped at 2 stay stopped).
A removal that fails halfway (a worktree git cannot remove) keeps the workspace's record, and the
agent in it, as it keeps it for the user's removal; the agent is moved only by the write that
forgets the workspace, so it is never left with no place. Its process goes on: its folder is gone
from under it, but it reaches nothing but through Flottille's tools, which work in `main`; the
next one starts in the project's folder.

## Git

Always the user's own `git`, spawned without a shell, with `-C <folder>` and `--end-of-options`
before refs and paths, `GIT_TERMINAL_PROMPT=0` and `GCM_INTERACTIVE=never` so that nothing waits
for a password. A call is cut after 30 s (status, rev-parse, log, the fetch) or 30 min (worktree
add, remove, prune), or as soon as it writes more than 32 MB on its output or its errors, killed
with its process group and waited for. Git and the steps never run inside a store transaction,
nor on the daemon's own thread.

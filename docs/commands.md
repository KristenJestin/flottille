# Commands

A command is a project's named instructions, sent to a session as `/name`: what a slash command of
an agent's own client holds (`docs/reference/multi-repo-case.md`, "Pull requests, merges…"). It
holds a name, a one-line description and its instructions, nothing else: no run, no grant, no
child. What the session it is sent to does then (a commit, a push, opening or merging a pull
request) goes through the gate's classes and the session's mode like any other call
(`docs/design.md` §7, `docs/tools.md`, "The gate").

Commands are Flottille's data about a project, kept in the project's file in Flottille's
configuration, never in the project's repositories. This document is the mechanism; the commands
themselves (open the pull requests of a workspace, merge a stack, close a workspace) are a
project's own, which it can start from Flottille's templates (below).

## The file

A command lives in its project's file (`docs/projects.md`), beside the tasks, the setup and the
skills:

```toml
[commands.open-prs]
description = "Open the pull requests of the workspace"         # one line, not empty
instructions = """
Report each repository's state (uncommitted, unpushed, ahead of its base), then push the branch
and open one pull request per repository with commits."""        # what the session is sent, not empty
```

The name is a project name's kind of word (letters, digits, `.`, `-`, `_`). An unknown key is
refused with its key, as every key of the file is.

**Former names.** Until #127 a command was a *procedure*, under `[procedures.<name>]`, and
`[commands.<name>]` held what are now the project's tasks (`docs/projects.md`, "Tasks"). The
former keys are still read for one release; at its start the daemon renames them in the file
(a `[commands.<name>]` with a `line` goes to `[tasks.<name>]`, then `[procedures.<name>]` becomes
`[commands.<name>]`), keeping every comment and everything else the user wrote, and replaces the
file at once. A name found under both a former key and its new one is refused, with both keys
named, and left where they are. A procedure's former `grants` and `children` are read as nothing
and removed at the same start, as `[agent_actions]` is. A procedure an agent asked to start that
the user had not answered yet is refused at the daemon's first start of this version, and the agent
told: "procedures were replaced by commands; start it again with /name".

A command may point at a file in place of holding its instructions:

```toml
[commands.review]
description = "Review the current change"
path = ".claude/commands/review.md"       # relative to the project folder; no instructions
```

Its instructions are then the file's text after its front matter, **read each time the command is
used**: a file changed is sent changed. A file that cannot be read when the command is sent (gone,
out of the project folder by a link, not text, or where it really is a sensitive place or a file
of secrets) sends nothing, and the sender is told why, never its content. A command
has `instructions` or `path`, never both: `command.edit` refuses instructions for one that points
at a file, whose text is the file's to edit.

## Importing a `.claude` folder

A project that already has commands in the Anthropic layout need not write them again. A command is
`.claude/commands/<name>.md`, named after the file, whose optional front matter may give a
`description`:

```markdown
---
description: Review the current change
---
Read the diff, then list what is wrong.
```

Flottille looks at the project folder's `.claude/commands` (its repositories' own `.claude`
folders, and the folders inside that one, are not looked at) and offers each `.md` file. Importing
one writes `[commands.review]` with its `description` and `path`: a command that **points at the
file** (above), not a copy. A file with no `description` has its first line, a heading's marks
dropped and cut at 100 characters, as its description. **Nothing is written in the project's
folder.**

As for skills (`docs/skills.md`, "Importing a `.claude` folder"), a file that cannot be imported
whole is shown with why and never imported half (a file name that cannot be a command name,
nothing after the front matter, a front matter that is not YAML or never closed, a file that cannot
be read, a link out of the project folder, or to a place the gate holds as sensitive or a file of
secrets, such as `.env` or `.claude/settings.local.json`, whose content is never read); what is
shown of a file is masked; a name the project already uses is `taken` and never
overwritten, and a file already imported is `imported`. The methods are `command.detect` and
`command.import` (`docs/protocol.md`), the command `flottille command import` (`docs/cli.md`).

## Sending one

`/name` in a message sends the command when `name` is one of the project's commands, `/name` stands
at the start of the message or after whitespace, and whitespace or the end follows it: "test
/deploy-preview" uses it, `/usr/bin`, an address and an unknown name stay text. A message may use
several. The session's agent gets the context the commands share once, then each command, in the
order of its first use, with its description and its instructions (a command used twice is given
once), then the message as it was written, each command marked `[command <name>]` at its place:

```
The message below uses the commands open-prs, close of project shop: their instructions follow, in the order they are used, then the message as it was written.

It runs in workspace login (branch shop/login).

Its repositories, by dependency level (a level is built on the levels before it):
- level 1: lib (base main, on origin)
- level 2: api (base main, on origin), web (base main, on origin)

A pull request's title follows the project's format: type(TICKET): subject

---

The command open-prs of project shop: Open the pull requests of the workspace

Report each repository's state…

---

The command close of project shop: Close the workspace once nothing in it would be lost

…

---

The message, each command marked [command <name>] where it was written:

[command open-prs] and the docs too, then [command close]
```

The context says the workspace and its repositories by dependency level (each with its base and
its remote, the levels read from the project's `depends_on`: a repository is one level after the
deepest of those it depends on among the workspace's), what the project says of its pull requests
(below) and the workspace's ticket when it is linked to one; a session in `main` gets the commands'
names and descriptions only. A command that points at a file reads it when the message is sent; if
one cannot be read, nothing is sent and the answer says which.

The marker is not escaped: a message that holds the text `[command deploy]` itself is read by the
agent as that command marked at that place. It grants nothing, the sender wrote it, and no
instructions are given for it unless the message also used `/deploy`.

The daemon keeps both texts with the message (`docs/events.md`, `agent.prompted`): what the agent
received, and what was typed with the names of the commands it used. Both are masked. The window
shows the typed text and nothing else, each command as the same chip as in the composer (the kit's
`TokenText`); what the agent received is not drawn, and stays in the event (`agent read --json`).
The queued message shows the typed text too, and taking it back (`agent.unqueue`) gives the typed
text back. The judge reads the recorded names, never the text: it
is shown what the user typed as their words and what the agent received as the project's text,
apart.

It works wherever a message is sent to an agent: the window's composer, `flottille agent send`,
the message of `agent start` and `agent run`, and an agent's own `agent_send` to its child. Nothing
starts that the user did not start: a command is a message, sent to a session that exists.

In the window, a word at the cursor that starts with `/`, anywhere in the message of a session's
composer, lists the project's commands, filtered as the user types; picking one completes that word
into `/name `, for the user to add what it is about, and Enter sends it. The commands are edited in
the project's Settings, section Commands.

**The environment.** In Ask and Auto, an agent's runs get their environment without forge
tokens, forge sign-in, SSH agent nor session bus, and with their pushes walled
(`url.<nowhere>.pushInsteadOf`), so a script cannot push behind the gate (`docs/tools.md`). In
Full, none of this holds: a run is the user's own, as in their terminal, with their whole
environment, no sandbox and nothing held back (`docs/tools.md`, "In Full, a run is the user's
own"), and a push in Full is such a run. `git push` is a call to judge, and a forced
one (even with a lease) is base. The gate judges; once a push goes, it runs as if the user had
typed it: a run that is itself a `git push` (its own line, no wrapper) the user, the judge or a
rule let through in Ask or Auto runs **outside the sandbox**, with no Landlock and the daemon's own
environment, in the run's folder. It signs in the way the user's git does, whatever the remote
(HTTPS or SSH) and the forge: their credential helper (`gh auth git-credential`, `libsecret`, Git
Credential Manager), keyring or SSH agent. One thing is kept: no hook (below). The project's and
the workspace's variables are not applied to it: they are a file a run may write, and one of them
(`GIT_CONFIG_PARAMETERS`) would undo the hooks setting. The dry run the project's commit checks
read before a push runs the same way.

**SSH from a run.** A run's `git fetch`, `pull`, `ls-remote`, `clone` (anything that reaches an SSH
remote) runs inside the sandbox with the user's `ssh` and its configuration, as their shell would.
The run's user namespace maps the user's id alone, so a file root owns is seen there as owned by
no one, and `ssh` refuses a configuration file it includes that is owned by neither root nor the
user (`Bad owner or permissions on /etc/ssh/ssh_config.d/…`). So each root-owned file that the
machine's `/etc/ssh/ssh_config` and the user's `~/.ssh/config` include (followed through their
`Include`s) is copied, as it is when the run starts, into a file system the run's namespace
makes, read-only, and put over the file at its own path: the same name and text, owned by the
user in the run. The text is root's, which no run can write; nothing of it is logged or shown. A
file `ssh` would refuse anyway, one its group or others may write, is not copied, so that `ssh`
still refuses it; a `~` in an `Include` of the machine's configuration is not followed either,
since `ssh` refuses it there. A root-owned `~/.ssh/config` is copied as what it includes is, and
a wildcard of the machine's configuration is expanded through a link to a folder, as `ssh` does
(a link-following expansion is for the machine's configuration alone: in `~/.ssh` the lent push's
own, which follows none, applies). What a run can write steers none of it: the machine's
configuration is followed only through root's files, the user's only inside `~/.ssh` (as the lent
push reads it), no pattern names more than 1024 paths over a whole walk, and each file is opened without following a link
anywhere on its path (`openat2`, Linux 5.6 or later: none is copied on an older kernel) or
waiting on a FIFO, then judged on what was opened, up to 1 MB. Each copy covers a file with the
device and inode of the one read, its path opened again in the run's namespace without following
a link: another file put there since is not covered. A folder of such files that root owns and
no one else can write (`/etc/ssh/ssh_config.d`, `/usr/lib/systemd/ssh_config.d`, as `ssh` judges a
file; a mode alone is no bar, its owner sets it back) and that holds 64 entries at most is shown
to the run whole, as it was when the run started: its copies, its links made again, and every
other entry bound from what it was, read-only, reached through no link and only while it is the
entry listed (one gone or replaced since is left out of the view). A file of it that an update replaces while
the run goes on (written anew and renamed over the old one) would otherwise take its copy away in
the run, whose `ssh` then refused the new file; a file added since is not seen by that run
either, and the next run sees both. A copy that cannot be made fails no command: it starts
without the copies, `ssh` refuses as before, and `flottille doctor` says it until a command gets
them again. A file system of the copies that cannot be taken away from over the folder it was
made on fails the start instead: the run is refused, and `flottille doctor` says why. What is
still left to `ssh`'s refusal is said by `flottille doctor`, one line each: a folder of copies
holding more than 64 entries (its files are given one by one, so a run's `ssh` still refuses one
replaced while it goes on), more than 64 root-owned files included, a root-owned file larger than 1 MB, and a root-owned file the user's
configuration includes from outside `~/.ssh` (which no start looks at, and doctor reads through
no link, so that no run steers what the daemon reads: copy it into `~/.ssh`), more than 1024
paths named by the patterns of the includes, and more than 256 files included when one past that
is root's. When a run's `ssh` still refuses a file (`Bad owner or permissions on <file>`), Flottille
adds a line to the run's output, and `flottille doctor` repeats the last one: the file, its owner
and mode on the machine and as a run started now sees it, why `ssh` refuses it (its mode, its
owner, the copies that failed, a file replaced while the run went on, one the settings do not
include) and what to fix (#1750). Two
other ways were weighed and set aside. Mapping root into the namespace too needs a setuid helper
(`newuidmap`), which an unprivileged daemon does not have. Running a run's fetches outside the
sandbox, as the push the gate let through, would read the repository's settings, which the run
writes, with the user's sign-in and no judge: the push is lifted because the gate read it, a fetch
is not judged.

**No hook.** In Ask and Auto, every line an agent runs gets `core.hooksPath=/dev/null`, given through
`GIT_CONFIG_COUNT` in its environment so that the agent's line is unchanged: the hooks are files of
the repository or of its configured hooks folder, which the agent writes. The repository's own
hooks (a commit message check) do not run for an agent's commits. What they check comes back as
the repository's **commit checks**, the user's own lines, run before the agent's `git commit`
without a shell (`docs/projects.md`, "Commit checks"); the hooks are only read to propose them.
In Full, a line runs with the user's own git settings and hooks, as in their terminal.

**Where the remote leads.** The remote is the user's to change, in their own clone, and a
workspace holds nothing of where it led when it was made: a push goes where the repository's
remote leads now, and a write of `forge` (`create`, `merge`, `checks`) asks the forge the
repository is declared on, which must be where the remote leads (below). An agent never changes the
remote (`git remote` and `git config` writes are to judge, `docs/tools.md`); the push itself is
the gate's, and once it lets it through it runs as the user's own (above).

## `forge`

The writes of the `forge` family (`docs/tools.md`, "The forge") that act on a workspace's branch,
which `forge_write` made until #141 (`pr-create`, `pr-merge-squash`, `pipeline-rerun`). Each call
is to judge; merging what the checks or a review block (`waive`) is base. Its `comment` and `edit`
act on a pull request by its number, and are in `docs/tools.md`:

`forge {action, workspace?, repository, title?, body?, draft?, waive?, method?}`

- `action`: `create`, `merge` or `checks`;
- `repository`: one of the workspace's repositories, by its path; another is refused, and so is
  one with no forge declared, or whose declared forge is not where its remote leads;
- `create` needs `title`, takes `body` and `draft`: `gh pr create -R github.com/<owner/name> --head <branch>
  --base <base> --title … --body …`, the base the one the workspace's repository started from, and
  a `--reviewer` for each of the project's reviewers (below), on Bitbucket as on GitHub (`draft` is
  refused for Bitbucket, whose `bkt` opens none);
- `merge`: the open pull request of the workspace's branch from the repository itself
  (not from a fork, which can have a branch of the same name) into its base, by `method`:
  `squash` (the default), `merge` or `rebase`, `gh pr merge <n> -R … --squash` (`--merge`,
  `--rebase`); another method is refused by the gate, and so is a `method` on another action. A
  squash takes `message`, the squashed commit's message (`--subject` its first line, `--body` the
  rest), refused with another method; left out, the forge writes its own. None
  open is refused. So is one no check ran on (`refused: the pull request #n of … is not merged: no
  check ran on this pull request…`), one whose checks were all skipped or neutral (`… all its
  checks were skipped (build), none passed…`), and one `gh` or `bkt` answers in a shape that
  cannot be read (`… it could not be read, so nothing verified it…`; on Bitbucket, `the checks of
  the pull request #n could not be read`): a repository with no CI merges nothing unverified. So
  is one whose checks fail or are still running, or whose review asks for changes (`… is not merged: its
  checks fail (build)…`), on Bitbucket as on GitHub (`docs/forges.md`), unless `waive` gives the
  user's words for merging it as it is (without checks included): the gate then holds the call for
  the user, in every mode, and the merge goes without looking at the checks once they allow it.
  When the forge refuses the method, and the repository does not allow it, the refusal names those
  it allows (`refused: acme/app does not allow merging by squash: it allows merge and rebase
  (method); nothing was merged`; on Bitbucket, the repository's own strategies that no method
  reaches follow as the forge names them: `…, and its own strategies ff and squash-ff-only (no
  method reaches them)`), read then (`gh repo view … --json
  squashMergeAllowed,mergeCommitAllowed,rebaseMergeAllowed`); another failure is the forge's own;
- `checks`: the failed runs of the branch's last commit (`gh run list -R … --branch <branch>`),
  each `gh run rerun <id> -R … --failed`; none failed is refused.

It is run by the daemon with the user's own `gh`, as `forge` `show` is: the agent never gets a token.

Beside them, the CI family (`pipelines`, `runs`, `run_view`, `run_logs`, and the writes `run`,
`stop` and `step`) runs any pipeline of any branch of the place's repositories with any variables,
each write to judge like the others: what each runs is in [`forges.md`](forges.md), "The CI
family".

**On Bitbucket** (`bkt`, Cloud and Data Center) the same three actions run under the same classes and
the same checks (the remote kept, the workspace's own pull request, not a fork's, into the recorded
base), through `bkt pr create`, `bkt pr merge --strategy <the method's>` and, on Cloud only, `bkt pipeline
run --ref <branch>` after the branch's newest pipeline failed: what each does, and what differs
from `gh`, is in [`forges.md`](forges.md#bitbucket).
It is listed to every agent of a project whose repositories declare a forge, in `main` as in a
workspace (a session running when the forge is declared is told, `docs/tools.md`, "When the
tools change"). Listing allows nothing: each call goes through
the gate's classes and the session's mode.

The checks of a call's arguments that need the forge (a draft on Bitbucket, the title's format)
are made when it is performed: after the judge or the user allowed it.

## The project's pull requests

What a project's pull requests look like is said once, in its file, for every command that
opens them:

```toml
[pull_requests]
title = "type(TICKET): subject"     # the title's format, in the project's words; told to the agent
reviewers = ["alice", "bob"]        # the forge's names, asked to review each pull request opened
template = "## Why\n\n## How to verify\n"   # the description of one opened without body
```

The title's format is told to the agent a command is sent to, which writes the titles; the reviewers are added by
Flottille to every `forge` `create`, so that no agent forgets one. A reviewer is one name of the forge
(no space, no comma, not starting with `-`). The template is the body of a `forge` `create` that
gives none (`docs/projects.md`, "Pull request template"). All are read as the file is when they
are used.

## Templates

Flottille ships three commands, written generically, which a project adopts with
`flottille command add <project> --template <template> [<name>]` or from its Settings in the
window: written into its file as they are, under the template's name unless another is given,
they are the project's own from then on, to edit like any other (its instructions are a
multi-line string). They are what
`docs/reference/multi-repo-case.md` runs by hand with slash commands. Their agents use Flottille's
tools only (`forge`, `tickets`, git lines through `run`),
never a forge's command line, so they work on every forge Flottille writes to.

| Template | What its agent does |
|---|---|
| `open-prs` | Reports each repository first (uncommitted work, commits on no remote, commits ahead of its base, its pull request) to the user with `ask`, and stops if one holds uncommitted work; then, for each repository with commits of its own and no open pull request, pushes its branch and opens its pull request, its title in the project's format. None for the others. It makes no commit. |
| `merge-stack` | Checks every pull request first (reviews, comments, checks) and sends the user what blocks; then merges by dependency levels, the repositories of one level together, rebasing a branch behind its base and pushing it with a lease, waiting between levels for what the project says follows a merge (its pipelines, a release), re-running a pipeline failed outside the change once. A merge the checks or a review block goes only when the user waives it. |
| `close` | Audits each repository (uncommitted work, commits on no remote, commits of its own, its pull request): uncommitted or unpushed work, or a branch with commits whose pull request is not merged, stops it and is told to the user; otherwise it removes the workspace with `workspace` `remove`, held for the user, whose removal checks again, stops its commands in it and deletes its landed branches, and it goes on in `main`, then reports. |

What each call of theirs needs is the session's mode: in Ask, each push and pull request is a
card; in Auto, the judge allows what the user asked for and asks the rest. A push with a lease
(`merge-stack`) is base: it always comes to the user.

An agent never waits inside a tool call: when a template's agent must wait for something outside
(a pipeline, a release), it tells the user with `ask` what it waits for and ends its turn,
and goes on when it is written to.

The order of the levels is the project's `depends_on`: a repository that must be merged after
another (an end-to-end harness after the applications it observes) says so there.

## The command line, the protocol and the agents

| Command | |
|---|---|
| `flottille command list <project>` | The commands. |
| `flottille command show <project> <name>` | One command: its description, its instructions. |
| `flottille command add <project> <name> --description <d> (--instructions <t> \| --instructions-file <f>)` | Adds it to the project's file. |
| `flottille command add <project> [<name>] --template <template>` | Adds one of Flottille's templates, as it is. |
| `flottille command edit <project> <name> [--description] [--instructions \| --instructions-file]` | Changes what is given. |
| `flottille command remove <project> <name>` | Removes it from the file. |

The daemon writes the project's file where it stands: what the user wrote around a command
(comments, order) stays. The methods are `command.list`, `command.show`, `command.add`,
`command.edit` and `command.remove` (`docs/protocol.md`). A root agent does the same with its
`commands` tool (`docs/tools.md`, "The project"): its reads run at once, its writes are to judge.

## Tests

The gate's classes are tested on their own (`gate::tests`). The scenarios
run the fake agent's sessions through their MCP server, push to throwaway bare repositories and
write to the fake `gh` (`crates/flottille-fake-gh`), which answers `pr create`, `pr merge`,
`run list` and `run rerun`, and to the fake `bkt` (`crates/flottille-fake-bkt`), which answers
`pr create`, `pr merge`, `pipeline list` and `pipeline run`; both record every call. Each template
has its scenario, the fake agent's session doing what its instructions say, on throwaway
repositories with bare remotes.

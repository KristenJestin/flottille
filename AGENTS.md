# AGENTS.md — Flottille

Instructions for any coding agent working in this repository. `CLAUDE.md` is a symbolic link
to this file: there is one contract, not two that drift apart.

## Project overview

Flottille runs coding agents for one person on their own machines: a daemon owns projects,
multi-repository workspaces (git worktrees), agent processes driven over ACP in a locked-down
"bare mode", their tree (an agent's sub-agents are real agents tied to a parent, which Flottille
wakes when something happens to them), and the permission gate every tool call goes through.
A command line (`--json`, `watch`), a local MCP server and a GPUI window are its clients.

**Read [`docs/design.md`](docs/design.md) before any work**, then the reference it points to for
the part you touch (`docs/reference/`). Those files are the specification; this file is how to
work.

Flottille is generic: nothing in it is specific to one machine, one desktop, one forge or one
agent. Paths come from XDG, links open with the system's default handler, colours are
Flottille's own unless the desktop provides a theme to follow (`docs/design.md` §10). What the user
reads is in English, and will be in French too: every sentence of it is taken from one place ("A
sentence comes from the file").

## Commands

```
cargo build
cargo test
# before one test binary alone (cargo test -p flottille --test <group> [<file>::]), build the fakes it spawns:
cargo build -p flottille-fake-acli -p flottille-fake-agent -p flottille-fake-bkt -p flottille-fake-cargo \
  -p flottille-fake-claude -p flottille-fake-codex -p flottille-fake-gh -p flottille-fake-mcp -p flottille-fake-pnpm -p flottille-fake-server
cargo test -p flottille --test group_window_session window_conversation::   # one test file
cargo nextest run -p flottille -E 'binary(group_window_session) & test(/^window_conversation::/)'
cargo clippy --all-targets -- -D warnings
cargo fmt --check
tools/commit-message.sh --range origin/dev..HEAD
git config core.hooksPath .githooks     # once per clone: the commit-msg and pre-commit hooks
```

## Principles

### 1. Think before coding

**Don't assume. Don't hide confusion. Surface tradeoffs.**

- State your assumptions explicitly. If uncertain, ask.
- If multiple interpretations exist, present them; don't pick silently.
- If a simpler approach exists, say so. Push back when warranted.
- If the code and the issue disagree, the issue wins; if the issue is wrong, say so instead of
  quietly deviating.

### 2. Simplicity first

**Minimum code that solves the problem. Nothing speculative.**

- No features beyond what the task asks. No abstractions for single-use code.
- No configurability that was not requested.
- No error handling for impossible scenarios. If 200 lines could be 50, rewrite.

### 3. Surgical changes

**Touch only what you must. Clean up only your own mess.**

- Don't "improve" adjacent code, comments or formatting. Don't refactor what isn't broken.
- Match existing style. If you notice unrelated dead code, mention it, don't delete it.
- Every changed line must trace directly to the task.

### 4. The failing test first

**Define success criteria. Loop until verified.**

- Write the test that fails first, see it fail, then make it pass.
- "Fix the bug" → a test that reproduces it, then the fix.
- Every scenario of the issue gets a test named after it. A scenario without a test is a
  defect, not a TODO.

## Code style

- Rust 2024, `cargo fmt`, `cargo clippy -- -D warnings` clean.
- Code, identifiers, comments, docs, issues and commits are in English.
- Building blocks: tokio, `rusqlite` (bundled), `serde`/`serde_json`, `clap`,
  `agent-client-protocol` (ACP), `rmcp` (MCP), gpui-kit on GPUI Fast (window). Git is the user's
  own `git` binary, spawned without a shell, never a git library. Adding another dependency of
  weight is said in the pull request.
- A comment says why, not what.

## Motion in the window (non-negotiable)

**Everything that moves in the window is animated.** The maintainer said it once, and a window
pull request is not asked to be told again. The same durations and easing as everywhere
(the kit's `src/motion.rs`, `docs/design.md` §10), through the helpers of the kit, never a
second system:

- hover and press of every interactive element (a button, a row, a link, a chip, a toggle): its
  colours fade over `HOVER`. GPUI's own `.hover(..)` switches at once and is never used (a test
  refuses it);
- a state that changes (selected, chosen, focused, open): the fill, the ink, the ring, the
  chevron move over `PANEL` or `HOVER`;
- an element that appears or leaves, a message, an error, a block that is shown or hidden:
  it unfolds and fades in, folds away and fades out, with the gap around it;
- a row inserted into, removed from or moved in a list: it unfolds, folds away or slides;
- a fold or an unfold, a panel or a menu that opens and closes, a page and each of its
  sections that show up (staggered).

A window pull request, and a window issue, without its animations is incomplete: the review
sends it back. The pull request lists each element it animated; the checklist in
`docs/reference/gpui.md` is ticked in it.

Motion is the tenth of the **rules of the window** (`docs/reference/gpui.md`, "Rules of the
window"): four kinds of button, one confirmation dialog, results as toasts, a visible label on
every control, a state said once, one list pattern, the spacing scale. A screen builds them from
the components of the kit that hold them, never its own.

**The components live in the kit**, [`gpui-design-system`](https://github.com/KristenJestin/gpui-design-system),
shared with other GPUI applications: `flottille-window` depends on it by git, pinned to one of its
tags. A component that is missing or must change is added there first: a pull request in the kit
(its scenarios in the kit's tests, under the kit's own `AGENTS.md`), whose push publishes a tag;
then the bump of that tag here, in the pull request that needs it (`docs/reference/gpui.md`, "The
stack"). Nothing of Flottille goes into the kit, and no component is drawn here instead.

The one exception is a component that is **Flottille's alone**, which no other application could
use: it lives in `flottille-window`, never in the kit, and its scenarios are Flottille's tests.
The bot's face (`src/face/`) is one. Its expressions move on its own curves (the prototype's,
`docs/research/face.html`: anticipation, overshoot, blinks, glances), with its own frame and
timer loop, drawn as a view of its own; only a change of its head or its colour moves as the kit
does (`motion.rs`'s `COVER` and ease-out), and reduced motion jumps it as everything else. The
kit keeps only what any application could use.

## A sentence comes from the file (non-negotiable)

**No sentence the user reads is written in the code of a screen.** The window's are in
`crates/flottille-window/locales/en.yml`, by a key that says where the sentence is and what it is
for (`settings.judge.not_changed`), never its English, and said with `say!` or, when a count
changes it, `say_count!` (`docs/reference/gpui.md`, "The sentences"). A sentence is whole, its
values in holes that have a name: never pieces put together, never an `s` added, and no fixed width
around it, as another language is longer. `tests/sentences.rs` refuses a sentence written in the
code; the pages not moved yet are its list, which only shrinks. The words the window and the phone
share stay in `flottille-protocol` (`words.rs`), never copied in either.

What an agent reads (tools, refusals, deliveries, instructions), the command line and the logs stay
in English, in the code.

## A command comes with its place in the window (non-negotiable)

**Everything the command line does has its place in the window**, unless it is a script's
business alone. A pull request that adds a `flottille <command>` (a heading of `docs/cli.md`)
adds, in the same pull request, its place in the window: the screen, dialog or menu entry that
calls the same daemon method, or a line of `crates/flottille/tests/window_parity.rs` saying why it is
for scripts only (what starts the daemon or the window, what a process pipes: a short list, each
with its reason). The test `every_cli_command_has_its_place_in_the_window` refuses a command that
has neither. A place needs its animations and its test as any window change does.

## Machines are one (non-negotiable)

**There is no distinction between the user's machines.** The maintainer has said it many times,
and each remote pull request still added a rule of its own for another machine. An agent, a
session or the user acting on another machine does exactly what they would do on their own:

- a device the hub paired as a `runner` is the user, with the user's powers: the hub is the
  trust, the pairing the only check between machines. A `controller` or a `viewer` stays bounded
  by its role;
- every action is sent to the machine of its target and runs there **through the very code it
  runs through locally**: no closed list of what may cross, no second path, no rule of its own;
- there, the caller is a full stand-in: its tree's mode (Full follows the tree, with no signed
  switch), the parent of what it launched, all its tools. No leave is asked that one machine
  would not ask;
- each machine keeps a local ghost of every session of another machine it shows, which only
  reflects; a close follows the whole tree across machines;
- a session an agent launched belongs to its launcher (its Agents panel, on any machine); the
  sidebar holds the user's sessions only.

The rule, whole, opens `docs/remote.md` ("Machines are one"). **A pull request, or an issue, that
adds a rule of its own for another machine is sent back by the review**, whatever it fixes: a
refusal, a leave, a mode, a list of what may cross, a row or a word that the same session on one
machine would not have. A machine changes only where it runs: it can be off (what waits for it
waits on the machine that sends it), and the hub stays the trust. What the rule replaces in the
design is marked there "Replaced by the rule (#1517)", kept until the code follows.

## Agents and safety (non-negotiable)

- **Bare mode is the product.** An agent Flottille runs has no built-in tool, no user setting,
  no skill, no plugin and no MCP server but Flottille's. A change that lets an agent run a shell,
  start its own sub-agents or reach anything the gate does not see is a defect, whatever it
  enables. **Full is the user's own terminal:** in a session the user put in Full, a command the
  agent runs is confined in no way and nothing is held back from it (their keys, SSH agent,
  sign-ins and keyring, Flottille's vault and device key included), and Flottille says so. Bare
  mode holds, the sandbox does not: the agent still has only Flottille's tools, `run` stays the
  only way, and the gate still refuses shell syntax and a launcher on a line.
- **No tool call waits for a human.** A call held for approval is answered at once; the result
  comes later as a delivery.
- **Commands run without a shell**, always: shell syntax is refused, never quoted around. The one
  exception is the user's own click on a shell block of a message (`run.start`, `docs/tools.md`,
  "Tasks and runs"): a block that needs a shell is given to one, as they would paste it into their
  terminal. No tool of an agent leads there; a command it runs in Full is the user's own terminal,
  there as everywhere.
- **Never read, copy, log or print credentials** of the agents or of the user (agent login files
  are only checked for presence). Secrets found in files or outputs are masked before they are
  stored or shown.
- **The vault is the only credential Flottille holds** (`docs/vault.md`): the user's secrets, in
  the OS keyring, never in a file of Flottille's nor the store. A secret is write-only: no method,
  client, tool, event, log or error ever returns it, agents see the entries' metadata only, a tool
  that needs one is given the entry's name and the daemon uses the secret itself, and every value
  is masked. A command an agent runs in Full reaches the keyring as the user does, the vault and
  the device key included (`docs/vault.md`): what Flottille returns stays write-only, what code
  run in Full reads does not. Tests use the in-memory keyring their configuration chooses, never
  the real one.
- Flottille runs the agent CLIs the user installed and signed in to. It provides no login of its
  own.

## Testing

- **Tests never run a real agent, never use the real configuration, the real data folder, the
  real home or the user's repositories.** They use a fake ACP agent (a small program speaking
  ACP on stdio with scripted behaviour), temporary folders, throwaway git repositories, and a
  temporary `HOME` and XDG folders.
- A real agent run (it costs the user's quota) happens only when the issue asks for it, once, and
  is reported in the pull request.
- **Never open a window on the user's screens.** The window is tested with GPUI's test platform;
  a real window only in a headless nested compositor (`docs/reference/gpui.md`).
- A test that fails only under load is rerun alone before the failure is called real.

### Adding a test file

The integration tests of `crates/flottille/tests/` link as **ten binaries**, not one per file
(each link of the crate is tens of seconds and gigabytes). A test file stays a file of `tests/`,
and is a module of one **group**: the `main` of the group in `tests/group/<group>.rs`. To add
`tests/<file>.rs`:

1. Write it with `use crate::common;` (and `use crate::guard;`, `use crate::kit_common;` when it
   needs them), never `mod common;`: the group declares them once.
2. Add two lines to the group that fits, in the alphabetical order of its files:
   `#[path = "../<file>.rs"]` and `mod <file>;`. A test file no group declares is never built
   (`autotests = false`), and the fast check selects nothing for it.

The groups: `group_agents` (the agents and their providers), `group_sessions` (sessions and their
tree), `group_forges` (forges, workspaces, services), `group_tickets` (tickets, projects),
`group_remote` (connections, vault, MCP, remote), `group_daemon` (the daemon, its protocol, the
CLI, the release and CI files), `group_systems` (what the daemon does on every system, the one group
macOS runs too), and the window's `group_window_session` (a conversation),
`group_window_shell` (the shell, settings, composer) and `group_window_work` (items,
reviews). Pick by what the file tests; a group that grows far beyond the others' build time is
split in a pull request of its own. A pull request's `Tests:` line names the files, never a whole
group ("When done"). A test is named `<file>::<test>`: to run one file,
`cargo test -p flottille --test group_<name> <file>::`.

Under `cargo test` the tests of a group share a process: a test never sets an environment
variable, changes the working folder or leaves a `static` that another test reads. (Nextest runs
each test in a process of its own, which hides such a test: CI is not what finds it.)

## How the work is organised

| Who | What |
|---|---|
| The maintainer | decides what is built, tries each milestone on their machine, and merges what they have not delegated |
| The lead agent | turns the maintainer's decisions into issues, launches the developing agents, reviews their work, keeps the tracker honest, and never hides a failure |
| Developing agents | implement one issue each: the failing test first, then the code, the verification and a pull request; they never merge |
| CI | `verify`, `commit-messages` and `shape` on every pull request |

### The tracker

- **Issues are the tickets, and a ticket stands alone.** It holds the what, the where, the "how
  to verify" and the base branch, with no local path. If it lacks one of them, ask rather than
  guess.
- The plan is cut into **milestones** (GitHub milestones), beside the labels `type:*` and
  `area:*`. A milestone ends on something the maintainer can use, and they accept it on their
  machine.
- **`dev` is the integration branch** and the default branch: a branch starts from
  `origin/dev` and its pull request targets it. `main` holds released versions. Beside them,
  `stable/X.Y` is the fix line of a released `X.Y` (backports only, by the label `backport X.Y`),
  and `next/X.Y` the version after dev's, which dev is merged forward into; a ticket branch starts
  from the branch its pull request targets (`docs/releases.md`, "The branches").

## Git and pull requests (non-negotiable)

- **Never commit, merge, rebase, push or force-push on `main`, `dev`, `stable/*` or `next/*`
  directly.** If you are on one of these branches, create a branch first (`feat/<n>-<topic>`,
  `fix/<n>-<topic>`). The `pre-commit` hook refuses it.
- Never rewrite published history. No `--no-verify`.
- One commit = one intent. No `wip` commits. Don't mix formatting and logic in one commit.
- Commits use the Git user configured on the machine.
- The subject is `<type>(<scope>): <subject>`: the **scope is required**, the subject is 72
  characters at most, starts lowercase, has no final period, and the type is one of feat, fix,
  refactor, test, docs, chore, build, ci, perf. `tools/commit-message.sh` is the judge (the
  `commit-msg` hook and CI run it).
- Scopes: `core`, `store`, `git`, `workspace`, `acp`, `agents`, `mcp`, `tools`, `gate`,
  `sessions`, `daemon`, `cli`, `gui`, `repo`, `ci`, `protocol`, `link`, `hub`, `mobile`,
  `android`, `site`, `tickets`.
- **Pull requests into `dev` are merged by squash only.** The title is a plain Angular subject.
  The description is written in the first person as the maintainer and ends with `Closes #<n>`.
- **A pull request the user can see carries a `Note:` line** in its description, at the start of its
  line: `Note: <one sentence, capitalised, what the user can do now>` (`Note: Drive another machine
  from the window, each action signed.`). A fix says what no longer goes wrong (`Note: A device can
  be removed while the hub is slow.`). It is written in the user's words: short, concrete, no crate,
  scope or protocol name, no pull request number. `tools/changelog.sh` builds the release's body from
  these lines and the "What's new" page says them (`docs/releases.md`, "What's new"). A pull request
  with no `Note:` line (ci, refactor, test, docs, chore, or invisible) is not on the page. The
  `shape` check warns, without failing, when a `feat` or `fix` touching the product has none; the
  pull request template has the place.
- **`main` gets no squash and no merge commit**: the release pull request `dev → main` is opened
  for review, and the `Release` workflow, not the merge button, closes it by moving `main`
  forward to a commit of `dev` (`docs/releases.md`, "Releasing").

## Security and privacy

- **This repository is public.** Nothing private goes into it, an issue, a pull request or a
  commit: no name of a real employer or client project, no private path, host, account or token.
  Examples and fixtures use invented data.
- Secrets are never printed, logged or committed.
- Nothing is published outside the pull request: no gist, no upload, no paste service.
- **A permission denial is never worked around**: do what remains, say what was refused.

## Working on a machine

- The machine is the maintainer's own, in use while you work. Never stop, restart or
  reconfigure their running programs, agents or sessions; run your own instance of Flottille
  with temporary folders.
- No artificial load: no stress runs, no parallel benchmark loops. Heavy builds run at low
  priority (`nice -n 19`), one at a time.
- Worktrees, logs and every other scratch file live outside the clone.
- Before removing a worktree, check it holds no uncommitted change and no unpushed commit
  (`git log HEAD --not --remotes`).

## GitHub gotchas

- Prefer REST (`gh api repos/…`) to GraphQL, which gets rate-limited.
- A body holding backticks or apostrophes is written to a file and passed with `--body-file`.

## When done

Run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test`, plus the
manual checks the issue asks for, and report the real output. If something fails, say so;
don't claim green.

A pull request's CI runs a fast check: the test binaries whose files it changes, up to 12 files that
name what it touches, and those listed on a line `Tests: <file> …` of its description
(`docs/releases.md`, "What CI checks"). List there
each test file your change can break that CI would not pick up by itself (`Tests: window_quotes
bot_tasks`), never a whole group: that is 30 to 45 minutes of one runner, and the run's summary
warns about it. The whole suite runs on `dev` after the merge.

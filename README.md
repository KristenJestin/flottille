<div align="center">

<img src="assets/brand/png/social-preview.png" alt="Flottille: coding agents on your own machine, with the window's session, its sub-agents and the Agents rail" width="100%">

[![Latest release](https://img.shields.io/github/v/release/KristenJestin/flottille)](https://github.com/KristenJestin/flottille/releases/latest)
[![Licence: AGPL-3.0](https://img.shields.io/github/license/KristenJestin/flottille)](LICENSE)
[![CI of dev](https://github.com/KristenJestin/flottille/actions/workflows/ci.yml/badge.svg?branch=dev)](https://github.com/KristenJestin/flottille/actions/workflows/ci.yml?query=branch%3Adev)

</div>

## What it is

Flottille runs coding agents on your own machines.

Each agent is a real process that Flottille owns, works in git worktrees Flottille prepared
(several repositories at once if your project has them), and uses only the tools Flottille gives
it. When an agent launches other agents, they stay tied to it: Flottille tells the parent when a
child reports, fails, gets stuck or waits for you, and wakes it when nothing happens for too long.
Agents are driven over [ACP](https://agentclientprotocol.com); Flottille runs the agent CLIs you
installed and signed in to yourself (Claude Code first). It has no login of its own. It is early
work in progress (see [`docs/design.md`](docs/design.md)), and four principles shape it:

- **Bare mode, and a gate.** An agent has no built-in tool, no user setting, no skill, no plugin
  and no MCP server but Flottille's. Every tool call goes through the gate: harmless calls pass,
  the others are judged or come to you, as the mode you chose (Ask, Auto or Full) says. A call held
  for you is answered at once and the result comes later, so no agent ever waits on a human.
  [`docs/design.md`](docs/design.md#42-bare-mode-the-agent-has-only-flottilles-tools) §4.2 and
  [§7](docs/design.md#7-the-gate) say more.
- **Sub-agents tied to their parent.** An agent's sub-agents are real agents. You talk to the
  root one; a child answers to its parent, which Flottille keeps informed and wakes:
  [`docs/design.md`](docs/design.md#5-parenting-and-waking-the-core-of-flottille) §5 and
  [`docs/agents.md`](docs/agents.md).
- **Workspaces across repositories.** A workspace is a branch of its own in each repository of a
  project, side by side, so one task can change an API and its front end together:
  [`docs/workspaces.md`](docs/workspaces.md).
- **A command line, an MCP server and a window.** A daemon does the work; they are its clients.
  `flottille --json` and `flottille watch` for scripts and status bars, a local MCP server for an
  agent running outside Flottille, and a window for everything else: [`docs/cli.md`](docs/cli.md)
  and [`docs/tools.md`](docs/tools.md).

## How it works

```mermaid
flowchart LR
    you([You]) --> window[The window]
    you --> cli[The command line]
    outside[An agent outside Flottille] -- "MCP, the pilot door" --> daemon
    window -- "the socket" --> daemon{{"The daemon"}}
    cli -- "the socket" --> daemon
    daemon -- "ACP" --> agent[A root agent]
    agent -- "launches" --> child[Its sub-agents]
    agent -- "every tool call" --> gate{{"The gate"}}
    child -- "every tool call" --> gate
    gate -- "held for you" --> window
    gate --> worktrees[(Worktrees of each repository)]
    daemon -- "prepares" --> worktrees
```

1. **You start a session** from the window or the command line, or an agent running outside
   Flottille does it through the MCP server's pilot door. The daemon prepares its workspace: a git
   worktree in each repository the work takes, on one branch.
2. **The daemon runs the agent over ACP**, the CLI you installed and signed in to, in bare mode:
   the only tools it has are Flottille's.
3. **Every tool call goes through the gate.** Harmless calls pass, the others are judged or come
   to you, as the session's mode says; a call held for you is answered at once, and its result
   comes later.
4. **Sub-agents stay tied to their parent.** An agent's sub-agents are real agents of the daemon;
   the parent is told when one reports, fails, gets stuck or waits for you, and woken when nothing
   happens for too long. You talk to the root agent, and read any agent of its tree.

## The pieces

- **The daemon** (`crates/flottille`, `flottille daemon`): owns the projects, the workspaces, the
  agent processes and their tree, and the gate; the core and its store are in
  `crates/flottille-core`, the socket's protocol in `crates/flottille-protocol`.
- **The command line** (`crates/flottille`): `flottille …`, a client of the daemon's socket that
  starts it when nobody listens, with `--json` outputs and a `watch` event stream.
- **The MCP server** (`crates/flottille/src/mcp.rs`): the tools of the agents Flottille runs, and
  the pilot door for an agent running outside it.
- **The window** (`crates/flottille-window`): a GPUI client of the daemon's socket.
- **The fake agent** (`crates/flottille-fake-agent`): a scripted ACP agent, for the tests and the
  screenshots below.

## Screenshots

The screenshots show the real window with an invented project (a recipes app with an `api` and a
`web` repository) and a fake agent that plays a script. `tools/readme-captures/run.sh` makes
them again.

![A session: the conversation with its lead agent, the tree of its sub-agents, and a permission waiting for you](docs/images/session.png)

**A session**: the conversation with its lead agent, the tree of its sub-agents, and a permission
waiting for you.

![A project's page: its repositories and the workspaces where the work happens](docs/images/project.png)

**A project**: its repositories and the workspaces where the work happens.

![Reading a sub-agent: it belongs to its parent, so only the parent takes your messages](docs/images/sub-agent.png)

**A sub-agent**: it belongs to its parent, so only the parent takes your messages.

## Installing

On Linux x86_64, into `~/.local/bin`, without root:

```
curl -fsSL https://raw.githubusercontent.com/KristenJestin/flottille/main/install.sh | sh
```

`sh -s -- --channel beta` takes the build of `dev`, `--channel alpha --branch <name>` a feature
branch's, when its pull request holds the label `alpha`; `flottille update` takes the latest of its
channel. Until the first stable release, `main` has no `install.sh`: take the one of `dev` (`…/flottille/dev/install.sh`). See
[`docs/releases.md`](docs/releases.md).

## Documentation

- [`docs/design.md`](docs/design.md): what Flottille is and how it is built, start here.
- [`docs/cli.md`](docs/cli.md): the command line.
- [`docs/projects.md`](docs/projects.md) and [`docs/workspaces.md`](docs/workspaces.md): projects,
  repositories and the places where the work happens.
- [`docs/agents.md`](docs/agents.md): the agents Flottille runs.
- [`AGENTS.md`](AGENTS.md): how to work on this repository.

## License

AGPL-3.0-only. See [`LICENSE`](LICENSE).

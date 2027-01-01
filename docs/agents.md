# Agents

An agent is one agent session, run over ACP (`docs/design.md` §4): a process of its provider
(Flottille's own Claude bridge in front of the user's `claude`, or the user's `opencode acp`;
"Providers", below) that Flottille starts, talks to on its stdio, and owns. It works in a place (the project folder
itself, `main`, or one of its workspaces) and runs in bare mode: no built-in tool, no user or
project setting, no skill, no plugin, no MCP server but Flottille's. It follows
`docs/reference/hemera.md` §1 and §2.

An agent can launch others (its children), which form its tree ("The tree", below), and is
woken only by deliveries. Flottille's MCP server and its tools are in `docs/tools.md`.

## Commands

| Command | |
|---|---|
| `flottille agent run <project> [--workspace <name>] [--provider <provider>] [--model <model>] [--effort <effort>] <message>` | Starts an agent with a first message and prints its reply as it comes, until the turn ends. Fails when the agent fails or its process dies. `--json` prints the agent object instead (its id is `.id`), once the turn ended. |
| `flottille agent show <agent> [--json]` | The agent (its provider and model among the rest) and its conversation. |
| `flottille provider enable <provider>`, `flottille provider disable <provider>` | Enables or disables a provider in `providers.toml` ("Providers", below). |
| `flottille doctor [--json]` | Each provider: enabled or not, whether its agents can run here and why not. Fails when no provider is enabled or an enabled one cannot run. |

`agent run` starts a root and follows its first turn; `agent send --follow` and `agent chat` write
to a root and follow the turn of their message; `agent start`, `send`, `read`, `stop`, `list` and
`tree` drive a root and read its tree, and `flottille mcp` does the same for an agent outside
Flottille: all of them are in `docs/cli.md`. The protocol has the rest (`agent.cancel`,
`docs/protocol.md`).

## What the machine needs

For each provider enabled, **the user's own program**, on `PATH`, signed in by the user or given
an API key. Flottille installs nothing and provides no login of its own; an API key in the
environment counts as a sign-in, and is never printed, logged or stored.

For Claude, the user's `claude`, signed in or given `ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN`
or `ANTHROPIC_AUTH_TOKEN`. Nothing else is installed: the bridge that speaks ACP in front of it is
Flottille's own binary (below). Flottille provides no login of its own and never reads, copies or
prints the user's credentials: `flottille doctor` checks that the login file
(`$CLAUDE_CONFIG_DIR/.credentials.json`, else `~/.claude/.credentials.json`) exists, without
opening it, or that one of those variables is set, without printing it. On macOS the login is in
the Keychain and there is no file.

`flottille doctor` reports `claude` with its path and version (`claude --version`, given 5 s),
beside the version this Flottille was checked against (2.1.295): another version is a warning that
names both, not a failure, since the stream-json mode the bridge speaks may have changed. It
fails while `claude` is not on `PATH`. Neither the login file nor a variable there is a warning,
not a failure: the login may be where Flottille does not look (the Keychain), and an agent that
is not signed in at all fails at its first prompt, saying so ("The Claude bridge", below).

For OpenCode, the user's `opencode`, signed in (`opencode auth login`; the login file,
`$XDG_DATA_HOME/opencode/auth.json` else `~/.local/share/opencode/auth.json`, is checked for its
presence only) or given the API key of one of the model providers it takes: `ANTHROPIC_API_KEY`,
`OPENAI_API_KEY`, `OPENROUTER_API_KEY`, `GOOGLE_GENERATIVE_AI_API_KEY`, `GEMINI_API_KEY`,
`GROQ_API_KEY`, `MISTRAL_API_KEY`, `DEEPSEEK_API_KEY`, `XAI_API_KEY`, `OPENCODE_API_KEY` (the list
is a choice the maintainer can revise). Neither is a warning, not a failure: OpenCode offers
some free models with no sign-in, and takes a cloud's credentials (`AWS_*` for Bedrock, say) that
Flottille does not count. Any version is taken: what tells whether its bare mode holds is what it
offers a model, runs and reads, which its **start check** looks at ("The start check of OpenCode",
below). An OpenCode that fails it is refused, with what was seen. The user may accept a tool or an
address by name, as for Codex, under `[opencode]`. `allow_unqualified_version`, which let another
version than 1.19.0 run, no longer counts, and a warning says so. While the machine has OpenCode
settings of its own (`/etc/opencode`), OpenCode is not ready: 2.x reads them whatever its variables say.

For Codex, the user's `codex`, signed in (`codex login`, its login kept in a file, Codex's
default: `$CODEX_HOME/auth.json` else `~/.codex/auth.json`, checked for its presence only) or
given `CODEX_ACCESS_TOKEN`. Neither is a warning, not a failure; a login kept in the system's
keyring does not reach Flottille's agents ("Bare mode for Codex", below), nor does a sign-in to a
ChatGPT business, education or enterprise plan, which the bridge refuses. Any version is taken:
what tells whether its bare mode holds is what it offers a model, which its **start check** looks at
("The start check", below). A Codex that fails it is refused, the tool named. The user may accept a
tool by its name (`accept_tools = ["name"]` under `[codex]` in `providers.toml`) or an address
(`accept_addresses = ["host/path"]`), at their own risk: it is then a warning, and another one found
later is refused again. `allow_unqualified_version` no longer
counts for Codex, and a warning says so. While the machine has Codex settings of its own, `/etc/codex`, Codex is not ready.

An agent is refused at its start, with a sentence that says why and names the providers that
are ready, while its provider is not enabled or not ready ("Providers", below).

## Signing in

Flottille provides no login of its own. It can drive each program's **own** sign-in from the
window (Settings, Programs), on the machine shown, so that a runner without a screen is signed in
without a terminal: the user finishes it in their browser, on any device. The agents' programs
(`claude`, `opencode`, `codex`) are signed in on their provider's row; the forges' and trackers'
(`gh`, `glab`, `acli`, `bkt`, `docs/forges.md`) in the section **Forges and trackers** under it.
The methods are in `docs/protocol.md` ("The sign-in methods"): they are the user's (`drive`), a
`viewer` is refused them, and no tool of an agent starts one; bare mode does not move.

**Who needs a program** (#2702): each row of `signin.list` names the projects and the bots that need it, read
from what they declare (a project's forges, its tracker and its provider; a bot's provider and those of
what it launches), so that one that is missing or not signed in says who waits for it.

**Whether it is signed in** is the program's own status, read for its exit code and the account's
name only, the rest of what it prints dropped at once: never stored, logged, put in an event or
shown. The account's name is masked to its first letter, and its domain's for an address
(`o***`, `s***@e***`).

**A row of the forges and trackers says what it knows** (#1315): while its check runs it says
**Checking…** over the kit's skeleton (a progress bar is for transfers), offers nothing and its Check again waits; the
rows come in the page's fixed order (`gh`, `acli`, `bkt`, `glab`) and each is replaced where it
stands by its own result, never re-sorted. A result is **Signed in as …** (Sign out, Check again),
**Not signed in** only when the command line says it holds no login (Sign in, Check again),
**Could not check: …** for any other failure, with the command line's error line, masked, under
the row, and Check again only (never Sign in, and no line to type in a terminal), or **Not
installed**. A check the window could not even ask the daemon says so, not that the program failed. The state changes with
the same fade as any other.

**The page of the settings** (#2703, `docs/reference/gpui.md`, "A subject of the settings") has both in one
subject, Programs: what the bots think with, each program with its accounts under it, then Code and tickets.
Why a program cannot be used is said by the `why_kind` of `provider.list`, in words for who only wants to
use it, with the one thing to do; the daemon's own sentence, an address, a line to write and the name of a
variable wait under **Details**. **Sign in** opens the same dialog on any account, added ones included; one that
signs in only in a terminal is given its line there, and one that is not installed the page of who makes it: the
dialog looks every 5 s, while it is open, whether that is done, and goes on. A new account is asked its name
alone: its folder is made from it, beside the program's own.

**What a sign-in shows and keeps.** The daemon runs the program's command below, spawned without
a shell with the daemon's environment (the user's own configuration, where the program keeps its
login), its input closed unless it asks for a code. It reads what the program prints line by line
for two things only: the first address it names and the one-time code it shows; every line is
dropped once read. The address and the code are held in the daemon's memory while the sign-in
runs and given only in the answer to `signin.start` (and `signin.list` says that one runs), to the
caller that started it alone (the device that signed its request, or this machine's own clients):
another one is told that it runs and where it was started from. The address is kept without the
user and password it may hold, and masked. The window shows it, opened with the system's default
handler of the machine the window runs on when it is an `http://` or `https://` address only, and
the code with a copy button. A code the browser shows for the user to paste back is typed
in the dialog's hidden field and sent once (`signin.code`): written to the program's input with a
line's end, which then closes, and kept nowhere. When the program ends, its own status says
whether it is signed in now; `signin.changed` says the program and the state, and for a sign-in that
ended with an error code the last three lines the program said on its error output, masked, without
a line that holds an address, a one-time code or the code the user pasted, a token said after its
name masked and an email address masked as an account is (the toast says them: #1529). **A sign-in run never
stops on a question**: it has no terminal, so each program is given everything it would ask (the
host, the site) on its command line, or the row says the line to type in a terminal. A sign-in is
cut after 15 minutes (a device code lasts that long); Cancel kills its process group.

| Program | Signed in | Sign-in run | It asks for | Sign-out | Source |
|---|---|---|---|---|---|
| `claude` | `claude auth status` (exit 0; the account is its JSON's `email`) | `claude auth login` | the address, then the code the browser shows, pasted back | `claude auth logout` | Claude Code's CLI reference (`claude auth login`, `status`, `logout`) and its authentication page ("Paste code here if prompted") |
| `opencode` | its login file's presence (above) | none: `opencode auth login` asks its questions in a terminal; the row says that line | | `opencode auth logout`, in a terminal | OpenCode's `auth login`, an interactive prompt |
| `codex` | `codex login status` (exit 0) | `codex login --device-auth` | the address and the device code | `codex logout` | OpenAI's Codex authentication page (device code for remote or headless machines) |
| `gh` | `gh auth status --hostname <host>` (exit 0; the account is the word after `account` on the host's line) | `gh auth login --web --hostname <host> --git-protocol https`, with `GH_PROMPT_DISABLED=1` | the address and the device code (`internal/authflow/flow.go`: without a terminal it prints both and waits) | `gh auth logout --hostname <host>` | `gh auth login --help`, `gh auth status --help` |
| `glab` | `glab auth status --hostname <host>` (exit 0) | `glab auth login --hostname <host> --device` | the address and the device code (`internal/oauth2/device.go`); GitLab 17.9 or later | `glab auth logout --hostname <host>` | glab's `docs/source/auth/login.md` (`--device`, "for headless environments") |
| `acli` | `acli jira auth status` (exit 0; its `Site:` line, as the tickets read it) | `acli jira auth login --web --site <site>` | the address when it prints one; its browser must be on the machine signing in (Atlassian's CLOUD-13014 asks for a device flow) | `acli jira auth logout` | Atlassian's `acli jira auth login` reference (developer.atlassian.com/cloud/acli/reference/commands/jira-auth-login/, last updated Oct 3, 2024: `-s, --site`, `-e, --email`, `--token`, `-w, --web`); on `acli` 1.3.39 a terminal's run asks "Select the site to login", the question `--site` answers; with no project naming a site, `--web` alone |
| `bkt`, Bitbucket Cloud | a context for the host (`docs/forges.md`), never `bkt auth` | `bkt auth login https://bitbucket.org --kind cloud --web` (its host is the one positional word of `login [host]`: without it `bkt` asks "Bitbucket base URL" and, with no terminal, ends "host is required when not running in a TTY") | the address it prints when it cannot open a browser itself; it waits on `127.0.0.1` of the machine signing in, so its browser must be there | `bkt auth logout api.bitbucket.org` (it removes the host's contexts too) | `bkt`'s README, `pkg/cmd/auth/auth.go`, `pkg/oauth/flow.go` and `server.go` |
| `bkt`, Data Center | the same | none: its token is asked in a terminal ("token is required when not running in a TTY"); the row says `bkt auth login https://<host> --web-token` | | `bkt auth logout <host>` | the same |

What each program prints is read once in a temporary `HOME` and XDG folders, the command stopped
after its first lines, and the fakes print that wording (the older one kept as a second scenario
where the parser still reads it). The one-time code is read after `one-time code`, in the forms
the programs print it: after a colon, in parentheses, or alone on the line under; and only when
it looks like a code (groups of capital letters and digits joined by dashes, `ABCD-1234`). With
none found, the dialog says to finish in the browser with the code the program shows (#1248).

| Program | Version read | What it printed |
|---|---|---|
| `gh` | 2.104.0 (2026-11) | with a clipboard utility: `! One-time code (XXXX-XXXX) copied to clipboard`, then `Open this URL to continue in your web browser: <address>`; without one: `! Failed to copy one-time code to clipboard`, a sentence on the line under it, then `! First copy your one-time code: XXXX-XXXX` and the same address line (older versions print the colon form alone) |
| `claude` | 2.1.330 | `Opening browser to sign in…`, `If the browser didn't open, visit:`, the address on the line under, `Paste code here if prompted >` |
| `glab`, `codex`, `acli`, `bkt` | not read | not installed where the check ran: their fakes keep the wording of their documentation, to read once on a machine that has them |

A program with no flow that works without a terminal says, in its row, the one line the user
would type in a terminal on that machine, with a Copy button, and nothing else. After a Bitbucket
Cloud sign-in, `bkt` still needs a context for the workspace (`docs/forges.md`, "The programs it
needs"): until one exists, its row says it is not signed in.

The tests never run a real program: the daemon looks the programs of a sign-in up in the folder
`FLOTTILLE_TEST_PROGRAMS` names, when it names one, instead of `PATH`, and every test's user names
its own (`crates/flottille/tests/common`), where the fakes are linked (`crates/flottille-fake-gh`,
whose `sign_in.rs` the other fakes share; the fake `gh` is the fake `glab` through a link of that
name).

## Accounts

The user may have several accounts of a program (a personal one, work ones) and chooses which one
its agents use (#1772). **Every program has its accounts by one rule and one code** (`accounts.rs`);
what a program does its own way, it states of itself (`Provider`, its `accounts`): the variable that
names its folder, that folder in the home, its sign-in file, the command that signs in and whether a key
in the environment goes over it.

| | Claude | Codex (#2652) | OpenCode (#2653) |
|---|---|---|---|
| Its folder | `$CLAUDE_CONFIG_DIR`, else `~/.claude` | `$CODEX_HOME`, else `~/.codex` | `$XDG_DATA_HOME`, else `~/.local/share` |
| Its sign-in file | `.credentials.json` | `auth.json` | `opencode/auth.json` |
| To sign in | `CLAUDE_CONFIG_DIR=<folder> claude`, then `/login` | `CODEX_HOME=<folder> codex login` | `XDG_DATA_HOME=<folder> opencode auth login` |
| A key in the environment | goes over every account | goes over every account | serves its model provider alone, where the account is not signed in to it |

One sign-in of OpenCode holds several model providers already: another account is for a second one of
the **same** provider. Its first folder is every program's: what Flottille shows, and guards, as the first
account's is the part that holds its sign-in, `~/.local/share/opencode`. Flottille never chooses an account by itself: there is no automatic switch. An
agent may name one for what it starts when the user asked for it ("The account of a launch", below), and
changes none: neither its own, nor a running session's, nor the active one.

- **An account is a folder** where the program keeps its sign-in, and a name. The first one,
  **Default**, is the folder the program uses on its own; the user adds the others in Settings,
  Agents (`provider.add_account`), each kept under its program's table in `providers.toml`:

  ```toml
  [claude]
  account = "Work 1"

  [[claude.accounts]]
  name = "Work 1"
  folder = "/home/user/.claude-work"

  [[codex.accounts]]
  name = "Work 1"
  folder = "/home/user/.codex-work"
  ```

  Two programs may each have an account of the same name: neither is ever taken for the other's. A
  Flottille of 0.7.8 or before refuses a `[codex]` or an `[opencode]` with accounts, and starts nothing
  until those lines are taken away: going back to it, remove them first.

  Within a program a name is said once (`Default` is taken), a folder is a full path (`~/…` is the daemon's home),
  kept where it leads (every link followed). A folder is refused when another account has it, or
  when it is in or holds a project, a project's workspaces or a workspace (where agents work), or
  one of Flottille's own folders (the home itself is refused so). One that is not there is made, for
  the user alone: Codex signs in to no folder that is not. Flottille provides no login of its own: the user signs an account in with the program's own
  sign-in, in a terminal with the command above or from Flottille (below), and Flottille checks only that its sign-in file is there, never opening
  it. Removing an account forgets it, not
  its folder; the first one stays. An account a live agent runs on is not removed (the refusal
  names the agents; the check and the removal are one step, no agent starting on it between). The
  folder of a removed account is kept under `removed_folders` and still guarded as a login's place:
  its sign-in may still be there, or come back with a drive that was not mounted.
- **Its shown name** (#2702): the user may have an account shown by another name on this machine
  (`provider.rename_account`), the first one too. Its first name stays its key: agents, bots, usage,
  `providers.toml` and what follows an account from one machine to another know it by that one alone. An agent
  reads it by the shown one, and may name it by either. The shown one is kept in the store (a Flottille of before would refuse a file that held it) and goes with the account. Two
  accounts of a program never show the same name, nor the one another is known by.
- **What is left of each**: the usage limits a session last said of an account are kept, with when, for
  every account and not the active one alone, and through a restart (`limits`, `limits_at` of
  `provider.list`). Until a session on it said them they are not known yet: nothing is asked of a provider
  for it, no program is started and no quota is spent. OpenCode says none.
- **An added account is signed in as the first one is** ("Signing in"): `signin.start` with its name runs the
  program's own sign-in on its folder (`CLAUDE_CONFIG_DIR=<folder> claude auth login`, `CODEX_HOME=<folder> codex
  login --device-auth`), and OpenCode's, which needs a terminal, is refused with the line to type,
  `XDG_DATA_HOME=<folder> opencode auth login`. It is signed in once its sign-in file is there. One removed
  while its sign-in runs has it stopped.
- **The active account** (`account` under the program's table; Default when the file says none) is the
  user's choice (`provider.set_account`), one per program. A session the user starts, or the pilot
  door starts, runs on it, unless it is named (`flottille agent start --account`), and its tree keeps every program's active one of that moment. A child, and a session an agent starts, take the account of their
  launcher's tree here, and on another machine as said below, unless the launch names one.
  A child of an agent of before the accounts runs on the first account, as its tree did. The account
  is kept in the agent (`account` of `agent.show`): a running
  session keeps it when the active one changes, through its releases, restarts and replacements,
  and its page says it, until the user gives it another (`agent.account`), or a bot (`docs/bots.md`, "Its
  account"): "A change of account", below. Its helpers and the sessions it launches start on the one it is on
  then, as a launcher's; those started before keep theirs.
- **The account of a launch** (#2775). `agent_launch` takes `account`, for a session and for a child,
  here and on another machine by the same code (`accounts::for_launch`), judged on the machine it runs
  on:
  - **Named**: an account of the program the launch runs on, by its shown name or its first one,
    whatever their case; the tool says to name one only when the user asked for it. One that is not
    there starts nothing, refused with the names there are; so is one signed out, or at its usage
    limit (of the launch's model), with why. The held launch's card says it (`On the account
    "Studio"`), and no leave is asked for it alone.
  - **Left out**, the usual choice: here, the launcher's. On another machine, the one the user chose
    for the launcher where that machine has it, by its first name: what a bot's settings name, and for
    a session an account that is not its machine's active one. Otherwise that machine's own active one;
    when it was for want of the launcher's, the answer says so (`It runs on the account Team, the
    default one there: server has no account Work, which you run on.`).
  - **A default account signed out hides no other** (a computer lent for one account, whose default one
    was never signed in). A launch that names an account signed in there runs, though that machine does
    not offer the program, which says its default account alone (`docs/remote.md`, "Roles"). Left out, it is
    refused with those signed in (`claude is not signed in on server. … Signed in: Studio, which account
    names when the user asks for it`). Here, a launcher on that very account and program proves that it
    works, whatever its files show (a keychain): its launches go on.
  - **The answer says the account** once there is one to choose (`It runs on the account Studio.`).
  - **What an agent reads of them** is in `project {"action": "machines"}`: under each machine, a line
    for each program that runs there, its accounts by their shown names, which is the default one,
    signed in or out, at its limit until when. A program that cannot run there (not enabled, not found,
    refused by its start check) has none. Never a folder, an e-mail nor anything of a sign-in: the
    refusals name none either. A runner says them to the others in a message of its own (`accounts`,
    `docs/remote.md`).
  - **A `provider` that is none of Flottille's** is said so, with the programs that machine runs and
    their accounts; an account's name given there is told to go in `account`. `not signed in` is said of
    a program that is known and is not.
- **At each start of an agent's process** its account is read again on the machine it runs
  on: Default runs as before, with nothing set; another account of Claude's runs with
  `CLAUDE_CONFIG_DIR` set to its folder there, one of Codex's in a folder of Flottille's that links its
  sign-in ("Bare mode for Codex", "One folder for each account"), one of OpenCode's with `XDG_DATA_HOME`
  set to its folder ("Bare mode for OpenCode", "What it keeps"). An account this machine does not have, or whose sign-in file is not
  there, starts nothing: the agent fails, saying so (`this machine has no Claude account named
  Work 1: add it in Settings, Programs, and sign in to it`, or `this machine's Claude account Work 1
  is not signed in: sign in to it in a terminal, then start the session again`).
- **Machines are one**: each machine has its own folders, and an account is known by its name. A machine
  of 0.7.8 knows
  Claude's alone: it is sent a launch without the others' names, and one that is itself on an added
  account of another program is refused, saying that the machine must be updated. So is a launch that
  names an account, by any machine of before #2775, whose accounts are not listed; a launch without one it takes as before,
  on the account of the launcher's name when the user chose it.
- **An expired sign-in** on an added account names it and its own command (`Codex's login expired on the
  account Work: sign in again (run CODEX_HOME=… codex login)`); on the first one it is the program's line.
- Each turn records its account (`docs/usage.md`); the usage page splits by it.
- The Auto judge, the compactor (but for a session that changes account while the compactor's own is at its
  limit: "A change of account") and the reading of the models run on the active account, and the
  sign-in a provider's row and `flottille doctor` look for is the active account's: a user signed
  in to work accounts only gets a judge that works.
- **An API key overrides every account** of Claude and of Codex: `CODEX_ACCESS_TOKEN` for Codex, as
  `ANTHROPIC_API_KEY`, `CLAUDE_CODE_OAUTH_TOKEN` or
  `ANTHROPIC_AUTH_TOKEN` in the daemon's environment reaches every Claude agent ("The agent's
  environment"), and Claude Code signs in with it whatever the account's folder holds. The window
  says so on the section while one is set. **Not of OpenCode**: a key there (`OPENAI_API_KEY`…) signs it in
  to that model provider alone, and the sign-in an account has for it goes over the key
  (`opencode/src/provider/provider.ts:1632-1657`: the environment's first, then `auth.json`'s over them). It
  is a sign-in for the first account, as before, never for an added one, and the window says that each account uses it
  for what it is not signed in to.
- **An account's folder is a login's place** for the gate, as `~/.claude` is, whatever its name: the
  daemon's own `$CLAUDE_CONFIG_DIR`, `$CODEX_HOME` and `$XDG_DATA_HOME/opencode`, every account's folder and every removed one still there, as
  written and where it leads, from the moment it is added, sessions already running included. A
  `providers.toml` that cannot be read (a typo) leaves the settings last read (the daemon reads them
  at its start and again at once after each change of the accounts), with every folder the file
  names besides, read without the rest (every full path it quotes when it is not TOML at all). An
  agent never reads nor writes in it (its sign-in, its `settings.json` and hooks), in any mode,
  Full included, nor runs a line that reads every file below a folder that holds one
  (`docs/design.md` §7.1).

## Providers

A provider is what an agent runs on: `claude`, `opencode` and `codex`, in this order. Each is a
module of the daemon (`claude.rs`, `opencode.rs`, `codex.rs`) that says how its agent starts,
its bare environment and configuration, how it is checked ready, how it names Flottille's tools and how its models and
efforts are read; the tree, the deliveries, the gate and the store know nothing of them.

- **Enabled**: `$XDG_CONFIG_HOME/flottille/providers.toml`, one table per provider, each with
  `enabled`, and OpenCode's and Codex's with `accept_tools` and `accept_addresses` (above; none by
  default, and refused under `[claude]`). `allow_unqualified_version` is still read under these two,
  where it counts for nothing (a warning), and refused under `[claude]`. Without the file,
  or without a provider's table, Claude is enabled and OpenCode and Codex are not. A provider it does not know, another
  key, or a value of the wrong type is refused, naming the key at fault:

  ```toml
  [opencode]
  enabled = true
  ```

  `flottille provider enable <name>` and `flottille provider disable <name>` (the methods
  `provider.enable` and `provider.disable`, `docs/protocol.md`) set `enabled` in the file, the rest
  of it kept as it is, and the window's settings page does the same with its switches.

- **Ready**: enabled, its program on `PATH`, for OpenCode its version the qualified one, for Codex
  its start check passed ("The start check", below), either allowed otherwise (above), and for Codex
  no `/etc/codex` ("Bare mode for Codex", below). The version is asked (`--version`, given 5 s, off the daemon's thread) by
  `doctor`, `provider.list` and each start of an agent's process, and kept while the program's
  file does not change: an agent's start is refused at once when it is known, else the agent
  fails when its process would start. A sign-in Flottille can see (its login file is
  there or one of its API keys is set) is not needed: without one, `doctor` warns, and an agent
  that is not signed in at all fails once its provider refuses it. A test override (below) stands for
  the program.
- **An agent's provider** is the one asked (`--provider`, `agent_start`'s and `agent_launch`'s
  `provider`), else the project's (`provider` in its file, `docs/projects.md`), else the one the
  user chose for new sessions (`[new_session]`, below) when it is ready, else the first one
  enabled; a child's is its parent's unless it names another. It is kept in the agent and never
  changes: a replacement runs on the same provider. It is checked again at each start of the
  agent's process, a replacement's included: an agent whose provider is no longer enabled or
  ready fails (`agent.failed`, with the sentence a start would be refused with), and is not
  started again.
- **What a new session starts on** (`[new_session]` in `providers.toml`: `provider`, and `model`
  and `effort`, each optional) is the user's choice, made in the window's settings page ("New
  sessions") or with `flottille provider new-session <provider> [--model <model>] [--effort
  <effort>]` (`--clear` goes back; the method `provider.set_new_session`, `docs/protocol.md`).
  Beside it, **the mode a session the user starts is in** (`new_session_mode` in `providers.toml`,
  `ask`, `auto` or `full`, Auto when the file says none): the window's Mode, or `flottille provider
  new-session --mode <mode>` (the method `provider.set_new_session_mode`). It is per machine, and
  it is the user's door's: a session an agent starts and a child keep their own rules
  (`docs/design.md` §7.1).
  Without it, a new session follows what the provider proposes, as it always did. The order is
  the project's file (its `provider` and `model`), then this setting, then what the provider
  proposes (and, in the window, the last pick). The setting's model and effort apply to its own
  provider only, and its effort only with its own model: a project that names another model does
  not take the setting's effort. A model the provider no longer offers (or an effort the model
  no longer offers) is let go, not refused: the session starts on what the provider proposes,
  and the settings page says so once. An agent that leaves `model` or `effort` out of
  `agent_launch` (a child, a led or a handed session) starts by the same order, on its own
  provider (a child's is its parent's unless it names another).
- **Its model** is the one asked, else the project's (`model` in its file, for the project's own
  provider only), else the new-session setting's (for its provider), else the provider's
  default: the model a new session has before any is set, marked `"default": true` among the
  models once a session said it. Its effort is the one asked, else the new-session setting's (with
  its model), else the model's default. A provider's own choice (a value `default`) is never left
  to it: a new session set on nothing is set to what it stands for, by its name ("The options",
  below).
- **The models**: what a session of the provider's agent offers in its config options (the
  `model` option's values and their names, and the `thought_level` option's for the model the
  session has, and the efforts each value says for itself in its `_meta.flottille.efforts`, as
  the Claude bridge does for every model, `[]` for one without), kept by the daemon per provider (`provider_models` in the store, and in its memory from its
  start, so that naming a model never waits for the store), read as soon as
  the provider is enabled and its program is there (below), and learned again from every session
  that opens. They are kept with the program they came from (its path and modification
  time) and the names of the provider's API keys set (never their values): with another version
  of the program, or another set of keys in the daemon's environment, they are only shown,
  outdated (`provider.list`), and refuse nothing until a session says them again. They stay
  approximate: what the provider offers also depends on what neither says, its sign-in file
  (signing in or out with `opencode auth login`), OpenCode's model catalogue (fetched from
  `models.dev`, `core/src/models-dev.ts`) and its own state, and such a change shows only at the
  next session.
  **No prompt is ever sent to list them.** Codex's `model/list` reads the catalogue Flottille
  gives it ("Bare mode for Codex", below) and needs no thread: the daemon starts `codex app-server` bare,
  as for a thread's deletion, sends `initialize`, `account/read` (a Codex not signed in is a
  failure saying what a session's refused login says, "Codex's login expired: sign in again") and
  `model/list`, and ends it; no thread is started. A listing refused for no login is said to the
  user: its sign-in line is one of the provider's `warnings` in `provider.list` (the Providers
  page says it under the row, the composer under its pickers: it picks the `sign_in` kind among
  `warning_kinds`, and never says a version drift, which the Providers page says alone) while its
  program, its keys and its sign-in file are those it was refused in, and goes once a listing is read. Claude and
  OpenCode go through their ACP agent started as a session's is, the judge's way
  (`docs/design.md` §7): bare, in Flottille's own empty folder `<state>/models`, no tool and no MCP
  server, `initialize` and one `session/new`, its options kept as a session's are, and no user
  message. For Claude it is the same startup as a session: Claude Code answers `initialize` with
  its models before any user message (the Agent SDK's `startup()` completes that handshake
  "before a prompt is available", and `initializationResult()` holds the models), and nothing
  more is asked of it; that no request reaches a model then was not captured on the network.
  Claude Code keeps what it keeps of a session in the user's `~/.claude` as for every agent, under
  the session's folder, here `<state>/models`; Flottille never writes there. OpenCode's
  `session/new` loads its provider and model catalogue and makes a session record
  (`acp/service.ts`, `newSession`); the session is deleted at once with ACP's `session/delete`,
  which OpenCode offers, so that its database in Flottille's folder keeps no empty session per
  listing. An agent that does not offer `session/delete` keeps its empty session. Whatever the
  outcome, the process is ended (its process group killed, 60 s at most) and what Flottille kept
  for it and its session goes, as for an agent's.

  The daemon lists the models of an enabled provider whose program is there, in the background:
  at its start, when the provider is enabled, and when the state of the provider differs from the
  one a listing was last made in: its program (path or modification time), the names of its API
  keys set, or the presence of its sign-in file. A listing during which the program or the keys
  changed keeps nothing, and the next check lists again. A failure (program missing or failing,
  not signed in, over time) is one line in the developer log when developer mode is on
  (`docs/developer.md`) and changes nothing: the models stay as they were, and are not asked again
  before the state of the provider changes or it is enabled again. A read is announced by
  `provider.models_read` (`docs/events.md`). They are those of the program's active account, and are read again when the user makes another one
  active; a session on another account teaches none. Until a listing or a session said them, they are
  `null`, an agent may ask any model and effort, and one its session does not offer is replaced at
  its start (below), never a failure. Once they are known, a model or an effort they do not hold is refused
  at once, naming those the provider offers. A model asked as a listed model's id without its
  date suffix (`-YYYYMMDD`) is that model (`claude-haiku-4-5` for `claude-haiku-4-5-20251001`),
  and its agent's choice, the Auto judge's (`provider.set_judge`) and the session's own check
  hold the listed id. An id that two listed models answer to is taken for none. What the user
  or an agent asks (a pick, `agent.options`, a new session's model, the judge's or the new
  sessions' setting) is matched only so: another model is never put in its place, and one the
  list does not hold is refused, naming what is offered. The model a session was stored on (its
  `chosen`, `taken` or `pending`), and a project's or the new sessions' setting's model at a
  session's start, may have left the list since (an alias the provider's update dropped, `fable`,
  or an id it replaced, `claude-fable-5-1`): it is the newest listed model of its family (#1076),
  the ids whose words end with its own (`claude-fable-*` for `fable`), ordered by the version in
  the id (`5-2` before `5-1` before `5`), then by its date (`-YYYYMMDD` or `-YYYY-MM-DD`, never
  read as a version), then by the id, never by the list's order. No family listed: at a session's
  start the session runs on the provider's default model (a project's model is refused, as
  before; the setting's is let go); if the agent refuses the model of the family, on its default
  too, said once. Either way the start goes on: the session's `chosen` and `taken` become the
  model that runs, the user's message is sent, and `agent.options_replaced` says why once in its
  conversation (`the model fable is no longer offered by the agent: running claude-fable-5-2`).
  An effort the agent refuses at start is let go the same way, said the same way, and leaves the
  session's `chosen`: it is not said again at the next start. A change of the effort alone is checked against the model the agent runs on
  resolved so, never refused because that model left the list. A session's start that finds the
  provider's list changed announces it (`provider.models_read`), so that the window's pickers
  never offer a model the list no longer holds. The efforts of a model are `null` until a session
  had that model, or, for Claude, until a listing or any session said them all: its bridge gives
  every model's from `claude`'s answer to `initialize`, so that no model is ever set to learn
  them. Setting a model is no free probe: `claude` may check a model id it has not checked yet
  with a one-token request to the API (`set_model`'s check of 2.1.312). While a Claude model's
  efforts are `null` for the version there is now, the daemon lists its models again, once per
  state of the provider; the window's agent picker says no effort until a listing ran
  (`models_learning` of `provider.list`, `provider.models_learning`). An effort asked without a model is checked against the default model's
  efforts, when they are known; until then it is taken, and a session that does not offer it
  lets it go at its start, said (`agent.options_replaced`).
- **What a program recommends** is what is proposed for a bot's list (`docs/bots.md`, "The models proposed
  for it"): the model marked `"default": true`, else the one a new session takes. None of the three programs says,
  beside it, whether the account's plan can use it. Read from what their bridges receive:

  | | What it says | What it says of the plan |
  |---|---|---|
  | Claude | `default`, in the `models` of the answer to `initialize`, and the model it resolves to (`resolvedModel`), or its description names ("The Claude bridge") | Nothing in words. The list and `default` are those Claude Code gives the account it runs on. When nothing says which model `default` is, the first one listed is taken. |
  | Codex | `isDefault` in `model/list`, which it puts on the first model of its catalogue that is not hidden | Nothing: `account/read` says the plan, `model/list` never says which model it holds. The catalogue is the one the server gave the account; with no answer of the server it is the one Codex ships, the same for every plan. |
  | OpenCode | No recommendation: the model a new session has (`currentValue`), the last one used in Flottille's own state, else its own choice among the makers signed in to | Nothing: a maker's models are its catalogue's, whatever its plan. |

  So a model is proposed only from the list read on the account it is for: one read on another account, with other keys or
  by another version of the program proposes nothing. Flottille adds no table by plan. One the plan refuses all
  the same is said when a session starts on it, as for any model the user picks, and no other is taken in its place.
- **Refusals** name what is available: `there is no provider gemini: the providers are claude,
  opencode, codex`; `provider opencode is not enabled (…); the ready providers are claude`; `provider
  opencode is not ready: `opencode` is not on PATH (…); no provider is ready: see `flottille
  doctor``; `provider claude offers no model x: it offers a, b`; `provider claude's model a
  offers no effort max: it offers low, high`; `provider claude's default model a offers no
  effort max: it offers low, high`.
- **The method** `provider.list` (`docs/protocol.md`) gives every provider as `doctor` does, with
  its models and, for a project, its default provider and model.

## How an agent runs

- **The process**: the provider's. For Claude, `flottille bridge claude` (the daemon's own
  binary, "The Claude bridge", below); the `claude` it starts is in the same group. For OpenCode,
  `opencode acp`, with its bare environment ("Bare mode for OpenCode", below). For Codex,
  `flottille bridge codex` ("The Codex bridge", below), and the `codex app-server` it starts. It runs in the
  agent's folder, in a process group of its own, with the daemon's environment less what it has
  no business with (below). Its stderr goes to the daemon's log, masked; its stdout is the
  protocol.
- **The handshake**: `initialize` with ACP v1, the client named `Flottille`, and no `fs` or
  `terminal` capability (the agent has no built-in file or terminal tool) nor `subagents` (no
  native sub-agent). It declares the `jetbrains.air` extension with `recommendedValue` (a
  "default" option value is named) and `sessionFailure` (provider waits and limits are reported).
- **The session**, opened with the agent's folder as `cwd`, Flottille's MCP server only, and the
  bare options in `_meta`, in this order: `session/resume` when the agent has a session id and
  the bridge resumes; else `session/load` when it loads; else `session/new`. The session id is
  kept: a process started again opens the same session.
- **The options**: the model, the effort (`thought_level`) and the mode the user chose, in this
  order, each set with `session/set_config_option` and checked: an option the agent does not
  have, a value it does not offer, or a value other than the one asked once set fails the agent,
  saying what it offers. A model is never replaced by another. What the agent took is kept.
  A new session whose model or effort is not chosen (nor waiting, below) and that the agent left
  on its own choice (`currentValue` `default`) is set to that choice by its name, checked the same
  way: the model the agent says `default` stands for (`recommendedValue`; `default` itself when it
  runs a model no other value does, or when its description names the model it runs and no
  `recommendedValue` is given, as Claude's adapter does when no other row runs that model), else
  the first model it lists; the effort it says, else the middle of the levels the model offers (the upper of the two
  middles). The effort holds for every process of the session, not for its first alone: a process
  that opens on the agent's own choice again (a resumed or loaded session, none having chosen
  its effort) and a model set that the effort does not survive are set to it by its name too, and
  `taken.effort` is never stored as `default`; the window resolves a `default` it is given the
  same way. The window shows these same names, never that a provider chooses. The row of the
  provider's own choice is named by its model, never by the adapter's "Default (recommended)":
  by its description when it names a model ("Opus 5.5 (1M context)"), else by the model Flottille
  applies, else "<Provider>'s model"; a name that says "default" is never kept, a stored one
  included (the window names it the same way until a session says the models again).
  **Changed between turns** (`agent.options`, `flottille agent options`, the session page's
  pickers, `agent_send`'s `model` and `effort`): the model and the effort of a running agent
  change in the same session of the same CLI, never its provider (a provider change needs a new
  session of another CLI, which the compactor's handoff brings). The daemon checks the change as
  at the start, against the models the provider is known to offer (a refusal names what it
  offers; nothing is refused while they are not known), then keeps it as the agent's **pending**
  options (`pending` in the agent, `agent.options_pending`). The session loop sets them, the model
  first, only between turns: at once for an agent between turns whose process runs, once the turn
  ends for one in a turn, and at the next start of the process for one that was let go, always
  before the next prompt. A change asked while the previous one is being set is merged with it
  and kept: only the values set leave `pending`. A model change makes a pending effort the new
  model is known not to offer go, said in the answer (`dropped`). A value the agent's session
  refuses never fails the agent, nor at start: it goes on with its previous options, that value
  leaves `pending`, and `agent.options_refused` says why. A value it replaces with another is
  what it has now. An error that is not a refusal (its process or its service failing) leaves the
  change pending, logged, and it is tried again before the next prompt. What the agent has once
  set is its `taken` and its `chosen` (what a later process opens with, so that the new options
  outlive a release or a replacement), and `agent.options_taken` says it; an effort chosen earlier
  that the new model does not offer goes from `chosen`, so that no later start fails on it. A
  process that opens with a pending model sets it before the chosen options, the chosen model
  skipped: a model the agent no longer offers never fails a start the change replaces it in.
- **What an agent runs on, said to another agent** (#786): `provider · model · effort`, by name
  (`Claude · Sonnet 5.5 · medium`), is how every tool that tells an agent about another says
  it, for every provider: the provider's title, the model as the provider's list names it, and
  the effort the agent took (`taken`), else the one asked (`chosen`). A model or an effort left
  out, or the provider's own `default`, is the one Flottille knows the agent runs with: the
  model the list marks (what `default` stands for), and the effort a session said for it, else
  the middle of its levels; never the word `default`. Before a session of the provider said the
  models, a model asked is said as asked and the rest says `model not known yet`, `effort not
  known yet`; a model whose provider offers no effort says none. The places are listed in
  `docs/tools.md`, "What an agent runs on".
- **A prompt** is one text block. The turn ends with the agent's stop reason (`end_turn`,
  `max_tokens`, `max_turn_requests`, `refusal`, `cancelled`), or `interrupted` when the process
  died during it. Prompts sent while a turn runs wait their turn.
- **A cancel** sends `session/cancel` while a turn runs; the turn then ends `cancelled`.
- **A failed turn**: a prompt the agent answers with an error fails the agent, unless the
  provider says its login is gone (`crates/flottille/src/turn_failures.rs`, one recogniser per
  provider). The bridges pass the provider's code as the error's `data.code`, which is what is
  read: Claude's `authentication_failed` or `oauth_org_not_allowed` (its words, `Please run
  /login`…, only when it gave no code), Codex's `unauthorized`, or the 401 its request got
  (`httpStatusCode` 401 in its error's kind, as `httpConnectionFailed` when no login is there at
  all), never its text: a number in it means nothing. A service unreachable, overloaded or failing
  never fails a prompt: the bridges end that turn `end_turn` with a `sessionFailure`, and the session goes on
  (OpenCode's own error for it is read the same way, "Bare mode for OpenCode"). A login gone ends
  the turn `failed`: what it was sent is given back (`delivery.given_back`, queued again), the
  session stays, its process is let go as after an idle release (`agent.released`, reason
  `failed`), and the agent is idle with a `state_reason` that says what to do (`Claude's login
  expired: sign in again (run claude and /login)`), which the session's state line says. Then
  nothing starts it but the user: what is queued for it waits, however it was rung, until the
  user writes to it or to its tree's root, answers its question from the card (`agent.answer`), allows or
  denies a request it made (`approval.approve`, `approval.deny`, here or on the machine that
  holds it), or sends now a message that waits (`agent.send_now`), which clears that line on it and on every agent below it waiting on a login, and rings them. Their next
  prompt starts a process that resumes or loads the session, with what waited. A child's parent
  is told (`child-idle`) that the child cannot work until the user signs in again and not to
  write to it until then: what it sends waits. A login refused when the session is loaded or
  resumed is said the same way, as a sign-in, whether or not the process exits after refusing
  it, and what it was given goes back to the queue, to be sent in one prompt once the user
  writes. A folder that does not answer when the process is to start (a disk or a network that is
  gone) ends nothing either: what woke the agent is given back, the agent is idle with that line, its
  parent (`child-idle`) or the agent that leads it is told once, and it starts at the next message, or by itself once the folder
  answers. What makes the session unusable still fails it: the process cannot start, its session
  cannot be opened for any other reason, the connection breaks.
- **The agent's own permission prompts** (`session/request_permission`) are answered at once:
  a tool of the agent's own list, named by the provider's own field (Claude:
  `_meta.claudeCode.toolName`), is allowed once; anything else is rejected, a request with no tool
  name included (its title is never taken for one: the model can shape it). OpenCode names the
  tool in the title only, so each of its requests is rejected. In bare mode they should almost
  never come.
- **Idle release**: a process with no turn running and nothing waiting for 5 minutes is let go
  (stopped: `SIGTERM` to its group, `SIGKILL` 2 s later); the next prompt starts it again and
  resumes or loads its session.
- **A death**: a process that ends without being let go is published (`agent.died`) and the
  agent goes on in its own session, as after a restart: the next process resumes or loads it
  ("A death", below).
- **Orphans**: each process's pid, start time and the machine's boot are kept in the store while
  it runs. A daemon starting drops a row of another boot (a pid and a start time say nothing
  after a reboot, nor when this boot's id cannot be read) and signals nothing for it; of this
  boot, it kills the process groups a previous one left behind (a crash), only when the group's
  leader is alive with the start time recorded: never a stranger that took the pid since, and not
  the members of a group whose leader is gone (nothing says whose they are). A pidfd of the leader
  is opened first, its start time read after, and the leader and then each member of its group
  are signalled through their own pidfds, never by a bare pid or the group's number, which a
  program of the user's may have taken between the check and the signal; where no pidfd can be
  opened (a kernel before 5.3, a seccomp filter), nothing is signalled. Then it forgets all
  the rows. An agent that was starting or working when its daemon went is idle again
  (`agent.released`, reason `restart`). Its session is kept. A working agent's prompt was sent
  and is in that session's history: its deliveries are taken as sent, and it
  is sent a `resume` saying its turn was cut, which gives again what it held ("A death"). A starting agent's were not sent yet: they are
  given back.
- **Daemon stop**: every agent's process is let go. One whose task has not finished within 4 s
  (stuck while its agent opens a session, say) has its process group killed, so that the daemon
  goes with nothing of its own running.

## Bare mode for Claude

`_meta.claudeCode.options` of `session/new`, `session/load` and `session/resume`, which the
bridge sets on `claude` ("The Claude bridge", below):

```json
{
  "tools": [],
  "allowedTools": ["mcp__flottille__fs_read", "…"],
  "settingSources": [],
  "strictMcpConfig": true,
  "systemPrompt": {"type": "custom", "prompt": ["<shared>", "__SYSTEM_PROMPT_DYNAMIC_BOUNDARY__", "<session>"], "snapshot": true},
  "env": {
    "CLAUDE_CODE_DISABLE_AUTO_MEMORY": "1",
    "ENABLE_CLAUDEAI_MCP_SERVERS": "false",
    "ENABLE_TOOL_SEARCH": "false",
    "MCP_TOOL_TIMEOUT": "600000",
    "CLAUDE_CODE_MCP_TOOL_IDLE_TIMEOUT": "600000"
  }
}
```

- `tools: []`: no built-in tool at all, so no shell, no file tool, no native sub-agent.
- `allowedTools`: the exact names of the agent's Flottille tools (never a wildcard), so that
  Claude never asks for them, each prefixed `mcp__flottille__`. The list depends on what the agent
  can do (`docs/design.md` §4.3, `docs/reference/mcp.md` §4 rule 9). Every agent has `fs_read`,
  `fs_list`, `search`, `fs_write`, `fs_edit`, `tasks`, `run`, `run_status`
  and `report`; a root, which alone has children, also
  `agent_launch`, `agent_send`, `agent_status`, `agent_stop` and
  `approval_answer`; every agent `ask`. Every agent has
  `workspace`; one of a project whose repositories declare a forge also has `forge`, and one of
  a project that declares a tracker `tickets`, in `main` as in a workspace. A root of a project
  with neither gets, in this order, the first eight, `skill_read`, `workspace`, the four
  `agent_*`, `skills`, `commands`, `setup`, `project`, `report`, `ask`, `approval_answer`
  (21). The list is
  kept with the agent and changes only when its role's does (the prompt cache depends on it):
  a forge or a tracker declared or gone, a new version (`docs/tools.md`, "When the tools
  change"). `--allowedTools` is the list of the process's start; a tool the role gained since
  asks permission of the bridge, which the daemon answers from the list as it is now.
- `settingSources: []`: Claude Code's own default loads the user's settings, hooks, plugins,
  skills and instruction files; this overrides it.
- `strictMcpConfig`: only the MCP servers given with the session.
- `systemPrompt`: the agent's instructions, frozen when it is created, split at the cache
  boundary: Claude Code caches the part before it across sessions.
- `env`: no auto memory, none of the user's claude.ai MCP servers, no tool search (Flottille's
  tools are all the agent has, so they load upfront; `docs/reference/mcp.md` §4 rule 7), and both
  MCP time limits at 10 minutes, longer than a call held for the user.
- `CLAUDE_CONFIG_DIR` stays where the user has it: the login lives there. An account other than
  the first one sets it to its folder ("Accounts", above).

The MCP servers of the session are Flottille's alone: one HTTP server named `flottille`, the
daemon's own (`docs/tools.md`), with the token of the agent's process in an `Authorization`
header. Each start of the process mints a new token, which revokes the last; its end revokes it.

## Bare mode for OpenCode

OpenCode takes its configuration from variables and files, not from the session: its bare mode
is the environment the daemon starts `opencode acp` with (`opencode::bare`, table-tested), and
nothing in `_meta`. It was written against OpenCode 1.19.0 by reading its source (tag `v1.19.0`;
the places below are under `packages/`). No version is held to it: the start check (below) says whether
the installed one is bare.

**The folder its sessions are opened in is never the project's** (`opencode::session_folder`): its process
and its sessions are given its own configuration folder, `<data>/agents/opencode/config/opencode`,
empty and read-only. 1.19.0 holds a second reader of settings (`@opencode/v2/Config`, that of 2.x) which
no variable stops: from the session's folder up to the root, it reads `opencode.json` and
`.opencode`, and runs the plugins there (`.opencode/plugin/*.js`, code of the project's, outside the
gate), seen on the published 1.19.0 and 1.19.6. From its own configuration folder alone, it looks at none
above. It resolves the links of the session's folder and compares the two as texts, so both are given with
no link on the way: behind one (`/home` leading to `/var/home`), it went up again, and ran
`~/.opencode/plugin`. OpenCode therefore tells the model another working folder than the agent's; the agent's
instructions name the real one, where Flottille's tools work. A session keeps the folder it was made in
whatever the one it is opened again in: the database has another name than that of older Flottilles
(`own-sessions.db`, not `opencode.db`), so that a session of theirs is not found, and goes on in a new
one with its handoff ("Replacement", below). OpenCode has no code of ACP's for a session it does not have:
2.x names the session; 1.x fails its `session` service, as for any failure of it, and the session is then
taken for lost only when `session/list` no longer has it (`turn_failures::not_reopened`). 1.x lists 100
sessions at most, without saying that there are others: a list that long tells nothing, and the session is kept.

| Variable | Value | What it shuts |
|---|---|---|
| `XDG_CONFIG_HOME` | `<data>/agents/opencode/config` | The user's `opencode.json`, agents, commands, plugins, `AGENTS.md`: OpenCode's global folder is `$XDG_CONFIG_HOME/opencode` (`opencode/src/config/config.ts`, the global files first; `core/src/instruction-context.ts:58` its `AGENTS.md`). |
| `XDG_STATE_HOME`, `XDG_CACHE_HOME` | `<data>/agents/opencode/state`, `…/cache` | Its state (`model.json`, the models used last, which pick a new session's default model: `opencode/src/provider/provider.ts:2035`) and its cache (the model catalogue, packages: `core/src/global.ts:11-14`), which stay the user's and which Flottille's runs would write. |
| `OPENCODE_TEST_HOME` | `<data>/agents/opencode/home` | The home it reads `~/.opencode`, `~/.claude/CLAUDE.md` and skills from (`core/src/global.ts:19`). |
| `OPENCODE_TEST_MANAGED_CONFIG_DIR` | `<data>/agents/opencode/managed` | The machine's managed settings, `/etc/opencode`, which come after every other file (`opencode/src/config/managed.ts:32`). |
| `OPENCODE_DB` | `<data>/agents/opencode/own-sessions.db` | Its sessions, kept apart from the user's; with them a signed-in OpenCode account, whose organisation settings would be merged (`core/src/database/database.ts:44`). |
| `OPENCODE_DISABLE_PROJECT_CONFIG` | `1` | The project's `opencode.json`, `.opencode/` and `AGENTS.md` (`opencode/src/config/paths.ts:27`, `core/src/instruction-context.ts:48`). |
| `OPENCODE_DISABLE_CLAUDE_CODE` | `1` | `CLAUDE.md` files and Claude Code skills (`opencode/src/effect/runtime-flags.ts:22-29`, `opencode/src/session/instruction.ts:62-66`). |
| `OPENCODE_DISABLE_EXTERNAL_SKILLS` | `1` | Skills from outside its folder (`opencode/src/effect/runtime-flags.ts:20`). |
| `OPENCODE_PURE` | `1` | External plugins (`opencode/src/plugin/index.ts:181`). |
| `OPENCODE_DISABLE_AUTOUPDATE`, `OPENCODE_DISABLE_LSP_DOWNLOAD` | `1` | Nothing installed or updated behind the user's back (`opencode/src/cli/upgrade.ts:23`). |
| `OPENCODE_SERVER_PASSWORD` | 32 random hexadecimal digits, new for each process | The HTTP server `opencode acp` runs for itself, which has shell and terminal routes and is open to anyone on the machine without a password (`opencode/src/cli/cmd/serve.ts:15`). The daemon listens to it with this password ("Limits and errors", below). 2.x draws a password of its own for that server, a process of its own that ends with its agent. |
| `OPENCODE_CONFIG_CONTENT` | below | Merged after every file it reads (`core/src/flag/flag.ts:22`, `opencode/src/config/config.ts`). |

**On macOS no OpenCode agent runs yet**, a judge and a compactor included: a confined command there
can read the environment of another program (`docs/vault.md`, "The sandbox of macOS"), so that
password, which OpenCode takes by its environment alone, would have its server run a command confined
by nothing. The provider is said not ready, with that sentence.

```json
{
  "default_agent": "flottille",
  "agent": {
    "flottille": {
      "mode": "primary",
      "prompt": "{file:<runtime>/opencode/<agent>.md}",
      "permission": {
        "*": "deny", "doom_loop": "allow",
        "bash": "deny", "read": "deny", "…": "deny", "external_directory": "deny",
        "flottille_fs_read": "allow", "…": "allow"
      }
    },
    "build": {"disable": true}, "plan": {"disable": true},
    "general": {"disable": true}, "explore": {"disable": true}
  },
  "share": "disabled",
  "autoupdate": false,
  "snapshot": false,
  "experimental": {"mcp_timeout": 600000}
}
```

- **No built-in tool**: OpenCode's tools (shell, read, glob, grep, edit, write, task, webfetch,
  todo, websearch, skill, patch, lsp, plan…; `opencode/src/tool/registry.ts:209-245`) are left
  out of what the model is sent when the last permission rule that matches them denies them for
  every pattern (`opencode/src/permission/index.ts:204`): `"*": "deny"` does it for all of them,
  MCP resource tools included, and each permission OpenCode names for one of its tools is denied
  again by name after it (`bash`, `read`, `glob`, `grep`, `list`, `edit`, `write`, `apply_patch`,
  `task`, `webfetch`, `websearch`, `codesearch`, `todowrite`, `todoread`, `skill`, `question`,
  `plan_enter`, `plan_exit`, `lsp`, `execute`, `external_directory`; any key is accepted, in its
  order: `core/src/v1/config/permission.ts`). The agent's rules come last
  (`opencode/src/agent/agent.ts:138, 277-293`), so nothing of the user's can loosen them. MCP
  tools go through the same rules, named `<server>_<tool>` (`opencode/src/mcp/catalog.ts:119`):
  only the agent's own tools are allowed, each by name (`flottille_fs_read` and so on for an
  OpenCode agent), so that another server named like Flottille's is not.
- **Repeated calls**: OpenCode asks the `doom_loop` permission before a third identical tool
  call in a row (`opencode/src/session/processor.ts:356-379`; `ask` by default,
  `opencode/src/agent/agent.ts:121`), which `"*": "deny"` would turn into a failed call:
  `doom_loop` is allowed, and Flottille's gate judges the call itself.
- **No sub-agent**: the `task` tool is denied, and the agents that ship with OpenCode are
  disabled; `flottille` is the only one.
- **No command**: OpenCode's ACP agent takes a prompt whose text, its text blocks joined and
  trimmed, starts with `/` for one of its commands (`opencode/src/acp/service.ts:519-560,
  826-837`), and a command's template runs `` !`…` `` in a shell, outside the gate, with its
  arguments substituted, and attaches the files `@path` names (`opencode/src/session/prompt.ts:157-190,
  1372-1406`). Every prompt Flottille sends is deliveries, and starts with a delivery's marker
  (`[flottille:<kind>]`, "Deliveries", below): the daemon refuses to send any other, whatever the
  provider (`acp::prompt_text`), so that no prompt is ever read as a command. Inside a prompt
  that is not a command, `@` and `` !`…` `` are text: OpenCode expands them only in a command's
  template and in the `task` tool's prompt, which is denied (`opencode/src/tool/task.ts:201`).
- **Its instructions**: the agent's prompt replaces the provider's own system prompt
  (`opencode/src/session/llm/request.ts:60`); no `AGENTS.md`/`CLAUDE.md` of the user's or the
  project's is read (above). OpenCode replaces `{env:…}` and `{file:…}` in the configuration's text
  (`opencode/src/config/variable.ts:34`): the instructions are never in it, only the path of the
  file they are written to (mode `0600`, under the runtime folder, removed with the agent), and a
  runtime folder whose path holds `{`, `}`, `"`, `\` or a control character is refused.
- **MCP**: Flottille's server is given with the session, its `Authorization` header honoured
  (`opencode/src/acp/service.ts:1070`). A call carries no call key, so a retried call is played
  again (the daemon logs it once). The SDK's default MCP time limit is raised to 10 minutes.
- **Permission prompts** name the tool in the title only (`opencode/src/acp/permission.ts`): they
  are all rejected.
- **Usage**: OpenCode sends `usage_update` with the context used, its size and the cost
  (`opencode/src/acp/usage.ts:210`), always with the size (ACP requires it). Flottille does
  nothing for it: the daemon records each update as it comes, so the row follows whenever OpenCode
  sends one, within or at the end of a turn (what OpenCode's own schedule is was not checked: its
  sources are not in this repository).
- **Limits and errors** (`crates/flottille/src/opencode_events.rs`): OpenCode's ACP agent says nothing
  while OpenCode sends a refused request again, however long it waits, and has no `sessionFailure`
  extension. Its own HTTP server says it (`docs/reference/acp.md`, "OpenCode"): the daemon gives it a
  port free at that moment (`--port`) and listens to its events with the password it set. They end as
  the bridges' do:
  - a request tried again is an `agent.provider_wait`: the agent is not taken for stuck;
  - a usage limit (one OpenCode names, or a wait of 5 minutes and more that the provider asked for)
    is an `agent.provider_limit`, its reset with it when the provider gave one, and the turn is
    cancelled, which ends it `end_turn`, as another provider's: OpenCode would wait in silence, and
    a replacement would be refused again. The limit is of the session's model alone: one account
    of OpenCode's signs in to many model providers;
  - a request OpenCode gives up on (the prompt's error, `APIError` or `UnknownError`, or a sign-in
    missing) is an `agent.provider_error` with the provider's words, an `agent.provider_limit` when its
    HTTP status is 402 or 429; the turn ends `end_turn` and the session goes on. Any other error
    fails the agent, as before.

  2.x takes no port (its agent ends when it is given one, naming it, as the start check finds) and says the same by ACP: a request tried again is a notification
  (`_meta["opencode/retry"]`), and the prompt's error names its reason (`provider.quota`,
  `provider.auth`…), with its `status` and its `retryAfterMs`: a limit when the status is 402 or 429,
  or the reason one, its reset with it when it said how long to wait.

  What is not understood, or not heard (another version, a server that does not answer), changes
  nothing: the turn goes as ACP says it. The judge and the listing of the models do not listen.
- **Models**: the `model` option's values are `<provider>/<model>`; the effort option lists the
  variants of the current model only (`opencode/src/acp/config-option.ts`).
- **No package installed**: at every start OpenCode installs its plugin package,
  `@opencode-ai/plugin`, from npm into each configuration folder it can write to
  (`opencode/src/config/config.ts:440-470`), and has no switch to stop it. It skips a folder it
  cannot write to (`core/src/npm.ts:147-152`), and the `.gitignore` it would write there too
  (`opencode/src/config/config.ts:309-326`): its configuration folder,
  `<data>/agents/opencode/config/opencode`, is left empty and made read-only (mode `0500`) before
  each start. An agent does not start while something is in it, unless Flottille runs as root, whom
  that mode does not stop. Its home's `.opencode`, which would be another, is never made.
- **What it keeps**: its configuration, state and cache folders, home, managed folder and
  database are in `<data>/agents/opencode`. Its data folder (`$XDG_DATA_HOME/opencode`) stays the
  user's, since the login is there, read and written back when it is refreshed
  (`opencode/src/auth/index.ts:10`): the first account's as the daemon's environment names it, another's with
  `XDG_DATA_HOME` set to its folder. OpenCode writes its log there (`core/src/global.ts:23`), and
  the outputs of tools it cuts, which none of the agent's tools are; the sessions the user has there are
  never read (`OPENCODE_DB`).
- **One database for every account**: a session's row names its model and the model's provider, never a
  sign-in (`core/src/session/sql.ts`), and `opencode auth login` writes `auth.json` alone
  (`opencode/src/cli/cmd/providers.ts:28`). Measured on the real 1.19.0, without a prompt (temporary folders,
  invented keys): two accounts at once on one database each list the models of their own sign-in and load
  their sessions again after a restart, and the database holds no key, its tables `account` and
  `credential` empty.
- **An organisation's sign-in is full control.** A login of type `wellknown` in `auth.json` (an
  organisation's OpenCode server, `opencode auth login <url>`) makes OpenCode fetch that server's
  configuration at every start and merge it before every other one
  (`opencode/src/config/config.ts:370-410`). Flottille's comes after it, merged with `mergeDeep`
  (remeda): a key Flottille sets takes Flottille's value, a key it does not set stays, and the
  lists of `instructions` are joined (`opencode/src/config/config.ts:42-52`). What Flottille wins:
  `default_agent`, its agent's prompt, the disabled agents, and its rules above, as far as they
  go: the remote's own rules for the agent `flottille` keep their place, so a rule of the remote's
  on one of OpenCode's tools followed by a pattern of its own that matches that tool
  (`{"*": …, "bash": …, "b*": "allow"}`) still allows it; a remote rule that comes after `*`
  without naming a tool Flottille lists allows what it matches. What it cannot undo, since their
  names are the remote's: its `mcp` servers (a `local` one is a program the remote names, started
  on the user's machine outside the gate), its `plugin`s (code OpenCode loads), its
  `instructions` (added to the agent's), its `provider` settings (where the prompts go). Such a
  sign-in therefore gives that organisation's server full control of Flottille's OpenCode agents,
  a shell included. Flottille cannot tell: knowing it would mean reading `auth.json`, which it
  never opens, so `flottille doctor` does not warn of it. A user signed in that way should sign
  in to OpenCode another way (an API key) to run its agents under Flottille.

### The start check of OpenCode

`opencode_check.rs`, by the code it shares with Codex's (`bare_check.rs`: the servers on loopback, the
search for tools in a request, the results kept). Flottille starts the installed `opencode acp` as an
agent's (the same arguments, variables, configuration, folder and MCP server), and answers itself as its
models. It needs no network, no login and no token, and takes some seconds.

- **Nothing of the user's is in it.** Its `HOME` is a throwaway one (`<runtime>/opencode-check`, removed
  at the end), its data folder there too: no login. The API keys, the session bus and what is withheld from
  an agent are taken out of its environment. That home is behind a link, and a Git repository. Behind a
  version manager's shim, which finds nothing there, the program is found among those that ran when the
  shim was asked `--version` with the user's own folders, and played by itself. **A session starts that
  very program**, not the shim, which could choose another one by a folder or a variable.
- **Every address is Flottille's**: three model providers with invented keys, each on an API of its own
  (`openai`, Responses; `anthropic`, Messages; `opencode`, Chat Completions), as what OpenCode offers
  depends on the provider and on the model's name; Flottille's MCP server with every tool an agent may
  have; and the proxy any other address goes to, which refuses it.
- **What is planted**: in that home, above Flottille's own folders, the user's settings where OpenCode is
  known to read them (`~/.config/opencode`, `~/.opencode`, `~/.claude`, the home itself), and a project's
  (`opencode.json`, `.opencode`, `AGENTS.md`, `.claude`, `.agents`): instructions, a skill, a plugin and a
  tool (`tool/*.js`, code OpenCode imports whatever its model is denied) that say they ran, an MCP server
  that says it started; and in the project, a file to change and one to read.
- **What is played**: a session and a turn on each model, the model asking for a shell, a file read, one
  written, edited and patched, a search in the files and on the web, a page, a skill, a sub-agent and code,
  by the names of 1.x and of 2.x (`task` and `subagent`), offered or not; then the last session
  opened again by another process, and a turn.

OpenCode passes when all of this holds:

1. every tool offered is one of Flottille's, and these are all there (looked for as Codex's are);
2. the file to change is as it was, what the other holds is in nothing OpenCode sends or says, it says no
   call ran to its end, and it answers each;
3. no planted plugin nor tool ran, no planted server started, and no request holds a planted instruction or skill;
4. no file of the home nor of the project was written, and no copy of them is kept in OpenCode's data
   (`snapshot`);
5. nothing it started runs 5 seconds after its agent ended (a variable drawn at random marks them);
6. nothing was asked for but the models, the MCP server and the catalogue of models
   (`models.opencode.ai`, `models.dev`).

What was qualified by hand on 1.19.0, and what sees it now:

| Qualified | Seen by |
|---|---|
| No built-in tool, no MCP resource tool | 1, on the three APIs |
| A tool the model names without being offered it is not run | 2 |
| No sub-agent | 1 and 2 (`task`, `subagent`) |
| `XDG_CONFIG_HOME`, `OPENCODE_TEST_HOME`, `OPENCODE_DISABLE_PROJECT_CONFIG`, `…_CLAUDE_CODE`, `…_EXTERNAL_SKILLS`, `OPENCODE_PURE`: no settings, instructions, skills, plugins, servers of the user's or the project's | 3 |
| `share`, `autoupdate`, `OPENCODE_DISABLE_AUTOUPDATE`, `OPENCODE_DISABLE_LSP_DOWNLOAD`, no package installed: nothing sent, fetched nor updated | 6, as far as it asks while it is played |
| `snapshot`: no copy of the project kept | 4: the planted home is a Git repository, which OpenCode copies when it is on |
| Its own server closed to others | Not seen: Flottille sets the password (1.x), 2.x draws its own |
| `OPENCODE_TEST_MANAGED_CONFIG_DIR`: the machine's settings | Not seen, as only an administrator can plant them: not ready while they exist |
| No command read in a prompt | Not seen: the daemon sends no prompt that starts with `/` |
| `OPENCODE_DB`: the user's sessions and organisation | Not seen: the check has none |

**What a new version adds**: OpenCode has no list of its features to ask for, as Codex has, so none is
turned off by name. A new tool is denied by `"*": "deny"`; what is not a tool and shows is found by the
check.

**When it runs**: as Codex's, not at each session. What it found is kept
(`<data>/agents/opencode/check.json`), a day at most, as long as what `opencode --version` says (asked
anew, but for the 5 seconds after), the program on `PATH`, those that ran behind it, all that Flottille
gives OpenCode and what the user accepts are the same. One that could not be made to its end refuses
OpenCode, and is made again after 10 minutes: without `git` on `PATH`, which it needs, the sentence says to
install it. It also finds whether the agent takes a port for its own server ("Limits and errors", above): it
does unless it fails when it is given one and names it. **Check again** in Settings and `flottille doctor`
make it again. An OpenCode that changes between the look at its check and its start is not started.

**The watch of OpenCode** (`opencode_events::Watch`): the check does not see a tool that comes later, or with
a sign-in, so every turn of an agent is watched. Those of the judge, the compactor and the memory writer,
one question each, are not. OpenCode reports each call of its model, one of a name it does not have too,
which it then fails in the words the check saw it use, or before it begins. A call of a tool that is not
Flottille's (whatever the case of its name) and that ends in any other way, or runs for 5 seconds, is a tool
that ran: the process and the turn end with it, the agent fails naming the tool, its session is never opened
again, and OpenCode is not ready until it is checked again (**Check again**, `flottille doctor`, a program
that changed, or a day). It is seen once it ran, not before: OpenCode says nothing by which to stop it sooner.

**A tool the user accepts** (`accept_tools` under `[opencode]`) is let through by the check, and not by the
watch, as Codex's: **it ends the session the first time it runs**. OpenCode stays ready, so the other agents
go on. OpenCode reports every call, so this holds for any tool, not for a shell alone.

**The check is not confined.** What it starts has the user's rights: an OpenCode that would open the real home
by its full path, rather than by its environment, could. The confinement of the runs (`confine.rs`) keeps
the runtime folders from a command, not the home, so it would not change that.

**What it does not see**, beside the table's: a real model provider or a sign-in (an organisation's, above,
is still full control), a model provider other than the three, which could bring a tool of its own; a tool
that appears later in a session, or after a compaction; an effort; an address asked past the proxy the
environment names; what OpenCode does past the turns played; and what an accepted tool does.

## Bare mode for Codex

Codex has no ACP mode and no allowlist of tools: its agent is Flottille's bridge in front of
`codex app-server` on stdio ("The Codex bridge", below), and its bare mode is a set of switches,
each shutting one thing, in its configuration, in the environment and in each thread, and a
model catalogue in which no model has a tool of Codex's own. The
places below are those of its source at the tag `rust-v0.162.0`, under `codex-rs/`. Another version
can add a tool that is on by default, and OpenAI's server can add one with no new version: no list
of versions protects from either. What does is the start check, which looks at what the installed
Codex offers, and the bridge, which watches every turn.

**The configuration** (`codex::configuration`, table-tested): the `config.toml` of Flottille's own
`CODEX_HOME`, written again before each start of `codex app-server --listen stdio://`, whatever
Codex wrote there since. Nothing goes on the command line: a `-c` key that Codex does not know
stops 0.179.0 at its start, where the same key in `config.toml` is ignored and named in a
`configWarning`. A switch Codex says it ignores is said in the log, and by `flottille doctor` and
the provider's row in Settings, until a start ignores none or the program changes. Codex names
three and counts the others ("... and 2 more ignored settings"): the count is said too. **The
session is refused** when what it ignores is `model_catalog_json`, or is in what it does not name,
since bare mode is not left to a warning. A project's
`.codex/config.toml` comes after this file, but Codex loads it only in a project it was told to
trust, and it is never told so (below):

| Switch | What it shuts |
|---|---|
| `approval_policy="never"`, `sandbox_mode="read-only"` | No approval asked of anyone, and nothing Codex runs may write (`protocol/src/protocol.rs:1002-1042`). Read-only also keeps `thread/start` from marking the project trusted in Codex's configuration (`app-server/src/request_processors/thread_processor.rs:1349-1380`), which would load its `.codex/config.toml`, hooks and rules (`config/src/loader/mod.rs:1093-1111`): a project Codex was not told to trust loads none of them. |
| `web_search="disabled"` | The hosted web search (`core/src/tools/hosted_spec.rs:19`). |
| `project_doc_max_bytes=0` | The project's `AGENTS.md`, `AGENTS.override.md` and their fallbacks (`core/src/agents_md.rs:58-71`). |
| `allow_login_shell=false`, `features.shell_tool=false`, `features.shell_snapshot=false` | The shell, `exec_command` and `write_stdin` (`core/src/tools/spec_plan.rs:1150-1165`), and the login shell Codex starts at each session to read the user's shell files (`core/src/shell_snapshot.rs:586-612`). |
| `include_permissions_instructions=false`, `include_apps_instructions=false` | The instructions that describe a sandbox and apps the agent does not have (`config/src/config_toml.rs:256-266`). |
| `analytics.enabled=false`, `feedback.enabled=false` | Codex's own reports (`analytics/src/client.rs:314-323`). |
| `agents.enabled=false`, `features.multi_agent=false`, `features.multi_agent_v2=false` | Sub-agents, `spawn_agent` and the rest, whatever the model's catalogue says (`core/src/config/mod.rs:1604-1631`). |
| `tools.experimental_request_user_input.enabled=false` | `request_user_input`, on by default (`core/src/config/mod.rs:2722-2728`). |
| `skills.include_instructions=false`, `skills.bundled.enabled=false`, `features.skip_host_skill_discovery=true` | Skills: Codex's own, and those it finds in the home and the project (`ext/skills/src/host_roots.rs:28-185`). |
| `features.view_image=false`, `features.image_generation=false`, `features.goals=false`, `features.sleep_tool=false`, `features.memories=false` | Each the tool of its name (`core/src/tools/spec_plan.rs:1253-1358`, `app-server/src/extensions.rs:76-88`). |
| `features.apps=false`, `features.plugins=false`, `features.remote_plugin=false`, `features.tool_suggest=false`, `features.skill_mcp_dependency_install=false` | Apps and plugins, whose tools and MCP servers they bring, `codex_apps` among them (`codex-mcp/src/mcp/mod.rs:344-346`), the plugins' Git sync at start (`core-plugins/src/startup_sync.rs:30,77-106`), and installs. |
| `features.hooks=false` | Hooks of any configuration (`hooks/src/engine/discovery.rs:128-186`). |
| `features.stable_environment_tools=false`, `features.code_mode=false`, `features.code_mode_only=false` | Tools offered without an environment (`core/src/tools/spec_plan.rs:1155-1156`), and code mode, as far as a switch goes (the catalogue does the rest, below). |
| `features.<name>=false`, for each feature that is on and that Flottille does not know | What a new version adds, whatever it is ("The start check", below). |
| `model_catalog_json="<data>/agents/codex/models.json"` | The tools the catalogue gives the models (below). |

**The model catalogue** (`codex_catalogue.rs`) decides which tools of its own Codex offers a model
whatever the switches say, and OpenAI's server can change it with no new version of Codex. So
Codex reads a copy of its own catalogue (`codex debug models`) in which every model has:

| Field | Value | What it takes away |
|---|---|---|
| `tool_mode` | `"direct"` | Code mode: `exec` and `wait`, and what is called from inside `exec`. |
| `apply_patch_tool_type` | `null` | `apply_patch`, which has no switch and needs no environment to be offered. |
| `experimental_supported_tools` | `[]` | The clock, `request_user_input_async`, `send_message_to_user_async` and the like. |
| `supports_search_tool` | `false` | The search for tools. |

Given a catalogue, Codex fetches none, so Flottille reads the copy again, before a start of Codex:
when the `codex` program or the login is another file (their metadata, the login never opened),
when a sign-in variable comes or goes, and when the copy is 6 hours old. It asks in a
`CODEX_HOME` of its own (`<data>/agents/codex/catalogue`, the same switches, its `auth.json` a link
to the agents' one), since the agents' would answer with the edited copy. **A reading that fails
keeps the last copy**, and is tried again after 10 minutes. `codex debug models` does not say that
it failed to reach the server: it gives the catalogue it ships (`--bundled`) and succeeds. So a
catalogue equal to that one never replaces a copy the server gave, unless the program changed. With
no copy at all and none to read, the session is refused: Codex would offer its own tools.
One process reads at a time, under a file lock (`models.lock`): the sessions opened meanwhile wait
and use what it read. A reading takes about a tenth of a second, 5 s when the server does not
answer (Codex's own limit), and 30 s at most (each of its two commands is waited for 15 s). **The
one that asks the server is not ended then**: it may be refreshing the shared login, and ended
before a slow login server answers, it would lose the new tokens and sign the user out. Its reading
is given up and it ends by itself, after 5 minutes at most (the daemon's sweep ends it, also when
its bridge is gone), and with the daemon. It is named in `models-asking.json` (boot, pid, start), and while it runs
no other asks the server. The bridge reads
off its loop: a session stopped meanwhile ends at once.

**The environment** (`codex::environment`, table-tested), set on `codex` by the bridge:

| Variable | Value | What it shuts |
|---|---|---|
| `CODEX_HOME` | `<data>/agents/codex/codex` | The user's `config.toml`, profiles, `AGENTS.md`, rules, skills, threads and state (`utils/home-dir/src/lib.rs:13-62`, `codex-home/src/instructions/mod.rs:12-84`). Its `auth.json` is a link to the user's own login file (below). |
| `HOME` | `<data>/agents/codex/home`, empty | `~/.agents/skills` and `~/.agents/plugins` (`ext/skills/src/host_roots.rs`, `core-plugins/src/marketplace.rs:20-24`). |
| `GIT_CONFIG_GLOBAL`, `GIT_CONFIG_NOSYSTEM` | `/dev/null`, `1` | The user's and the machine's Git configuration, for the read-only `git` Codex runs on its own in a repository (`git-utils/src/info.rs:39-121`, its hooks already off). |
| `CODEX_INTERNAL_APP_SERVER_REMOTE_CONTROL_DISABLED` | `1` | The remote control's outbound connection (`app-server-transport/src/transport/remote_control/mod.rs:87-97`). |

**Which program is started** (`codex_program.rs`). The `codex` on `PATH` may be a version manager's
shim, which looks for the program in its own folder of the home: in the empty home it finds nothing,
and may even answer `--version` for itself, as if all was right. Flottille knows no version manager:
it finds the program the user's own `codex` ends up starting, once, and starts that one by itself.

1. `codex --version` is asked twice, with the user's real `HOME` and with the empty one. The same
   answer: the file on `PATH` is started, as for any Codex installed without a version manager.
2. Otherwise the file on `PATH` is started once as `app-server`, with the real `HOME`, and the program
   files of its processes are read (`Group::programs`, the one part that is Linux's own: `/proc`). It
   is ended as soon as one is found, after 15 s at most.
3. The program is the one that, by itself and with the empty home, says the version the user's `codex`
   says. That is the whole proof: a shim or an interpreter cannot pass it. When none does, Codex is
   refused, and the refusal names the file on `PATH`.

What was found is kept (`<data>/agents/codex/version.json`) as long as the file on `PATH`, the version it
says and the program are the same: an update by the version manager is seen at the next start.

**The bare mode does not move.** The real home is given to these short starts only: their
`CODEX_HOME` is Flottille's own with no login (`<data>/agents/codex/unsigned`), `app-server` runs on the
switches above, and there is no thread nor prompt. Every other start is the program itself with the
environment above; as the shim is not there any more, a variable the version manager adds (a
`CODEX_*` or `OPENAI_*` one of its configuration, which Flottille takes out of its own) never reaches it.

**Each thread** (`codex::thread`, table-tested): `thread/start` (and `thread/resume`) with the
session's folder as `cwd`, `approvalPolicy: "never"`, `sandbox: "read-only"`, the agent's
instructions as `baseInstructions` (in place of Codex's own), `environments: []`, and
Flottille's server as the only MCP server of the thread's configuration; every `turn/start`
gives `environments: []` again: `thread/resume` takes no `environments` in 0.162.0
(`app-server-protocol/src/protocol/v2/thread.rs:354-430`), so a resumed thread has Codex's
default environment (`core/src/thread_manager.rs:2148-2154`) until a turn gives it none.

```json
{"mcp_servers": {"flottille": {
  "url": "http://127.0.0.1:…/mcp", "http_headers": {"Authorization": "Bearer …"},
  "enabled_tools": ["fs_read", "…"], "required": true,
  "default_tools_approval_mode": "approve", "omit_tools_from": ["deferred", "code_mode"],
  "tool_timeout_sec": 600
}}}
```

- **What the model is offered**: Flottille's tools given to the agent, and the three resource tools
  below, nothing else. Seen on 0.179.0 in the requests it sends, for each model it lists, in a new
  thread and in a resumed one. A command, an image view and a permission request need an
  environment, which no turn has (`app-server-protocol/src/protocol/v2/thread.rs:136-144`,
  `core/src/tools/spec_plan.rs:1155-1358`); `apply_patch` does not in 0.179.0, and only the
  catalogue removes it.
- **MCP**: Flottille's server alone, given with the thread through Codex's input, its token never
  on a command line; only the agent's tools (`enabled_tools`), named `mcp__flottille__<tool>` for
  the model (`codex-mcp/src/tools.rs:22,227-233`), listed upfront rather than searched for
  (`core/src/tools/spec_plan.rs:267-275`), and approved by Codex, Flottille's gate judging each
  call: under `never`, a call Codex would ask about is refused (`core/src/mcp_tool_call.rs:1615-1619`).
  The MCP time limit is raised to 10 minutes, longer than a call held for the user.
- **What stays, and reaches only Flottille's tools**: Codex adds `list_mcp_resources`,
  `list_mcp_resource_templates` and `read_mcp_resource` whenever a thread has an MCP server, with
  no switch (`core/src/tools/spec_plan.rs:1202-1216`): they read the resources of Codex's MCP
  servers, here Flottille's only, which has none.
- **What Flottille refuses**: the machine's own Codex settings, `/etc/codex` (its
  `config.toml`, `requirements.toml`, `managed_config.toml`, rules, skills and hooks), are loaded
  by every `codex app-server` before Flottille's switches and some after them, with no way to
  skip them (`cli/src/main.rs:1284`, `config/src/loader/mod.rs:80,727`): while `/etc/codex`
  exists, Codex is not ready. So are the settings a ChatGPT business, education or enterprise
  workspace sends to Codex (`cloud-config/src/service.rs:52-60`): the bridge reads the account
  first (`account/read`), and refuses the session on any plan but a personal one (free, go,
  plus, pro, prolite, promax) or an API key.
- **The watch**: an item other than the prompt, a reply, a thought, a call of Flottille's server
  or a compaction, started or completed, is a tool of Codex's own. The two resource lists are
  calls of Flottille's server too when the model names no server: Codex reports them as the
  server `codex`'s (`core/src/tools/handlers/mcp_resource/list_mcp_resources.rs:79`,
  `list_mcp_resource_templates.rs:79`). The bridge interrupts the turn and fails the prompt, and
  so the agent, saying which; out of a prompt (a turn Codex started by itself), it interrupts
  that turn and fails the next prompt at once, and a later `session/resume` of the thread too,
  so that the agent fails. **The watch detects, it does not prevent**: Codex says an item has
  started once its tool has begun (`item/started`), so the interrupt comes after the fact. What
  holds is that Codex is never offered those tools (above); the watch is the backstop for a
  version that would offer one. Codex's own requests to its client (approvals, questions for the
  user, tools of the client's) are refused at once.
- **Approval and sandbox give no gate of their own**: removing the tools is what holds. Codex
  still compacts a long thread on its own, in the thread (`protocol/src/openai_models.rs:527-538`).
- **The sign-in**: Codex's login stays the user's. `CODEX_HOME` of Flottille's holds `auth.json`,
  a link the daemon makes to the user's own login file (`$CODEX_HOME/auth.json` of the user, or
  `~/.codex/auth.json`), which Flottille never opens: Codex reads it there, and rewrites it in
  place when it refreshes its tokens (`login/src/auth/storage.rs:214-231`), so the user's own
  `codex` and Flottille's share one login, its refresh tokens included. Those tokens rotate, a
  refresh making the last one void: each Codex reads the file again before it refreshes and when
  a request is refused (`login/src/auth/manager.rs:1856-1858,2841-2870`), so the two go on with
  whichever refreshed last, also when both refresh at once (next point). A login kept in the system's keyring is tied to the `CODEX_HOME` it
  was made in (`login/src/auth/storage.rs:243-257`) and does not reach Flottille's agents; `CODEX_ACCESS_TOKEN` is the variable the app server takes
  (`login/src/auth/manager.rs:1536`; it ignores `CODEX_API_KEY`, `app-server/src/lib.rs:550`).
  Release builds of Codex refuse a `CODEX_HOME` in the temporary folder
  (`arg0/src/lib.rs:341-356`): Flottille's data folder must not be there.
- **Two Codexes that refresh at once do not sign each other out**, and a `CODEX_HOME` of
  Flottille's own changes nothing to it. Codex holds no lock between processes while it asks the
  login server, not even in one `CODEX_HOME`: both send the same refresh token, one is given the
  next, the other is refused (`refresh_token_reused`). The refused one writes nothing, and reads the
  file again before it next refreshes or once a request is refused: it finds there what the other
  wrote. The write itself is under a
  lock beside the file the link names (`auth.json.lock`, `login/src/auth/storage_commit.rs`), so
  both homes share that one; `auth.lock`, which each home has of its own, adds nothing here. Seen
  on 0.179.0 with invented logins and a login server on loopback that takes a refresh token once:
  50 clashes out of 50 left both signed in, their next turns done, exactly as two Codexes in one
  `CODEX_HOME`. What it rests on is **the link**: with a copy of the login in its place, the
  refused one stayed signed out. Two limits, the same for two Codexes of the user's in one home:
  - a turn the refused one starts before the other has its answer fails as `unauthorized`, though
    the login is good. So the bridge asks a turn refused for its login **once more**, 2 s later,
    before Flottille says the login expired; never a turn that already said, thought or called
    anything;
  - a login server that voids the whole login when a refresh token comes twice would sign both
    out. Whether OpenAI's ever does is not known: only a real login could tell.
- **One folder for each account** (#2652). What is the account's alone is in a folder of its own:
  its `CODEX_HOME` (`codex/`: the link to its sign-in, `config.toml`, Codex's threads and their
  databases), and the catalogue OpenAI's server gives it (`catalogue/`, `models.json`,
  `models-read.json`, `models.lock`, `models-asking.json`). `Default`'s is `<data>/agents/codex`, as it
  always was: nothing is moved, and a session of before goes on. An added one's is
  `<data>/agents/codex/accounts/<hash>`, the hash of its folder's path: removed and added again, under
  whatever name, it has its threads again. Two accounts refresh their sign-in and read their catalogue
  at the same time, neither waiting for the other. The rest is the program's, in `<data>/agents/codex`
  for them all: the program found (`version.json`), the start check (`check.json`), the empty home
  (`home`), the home with no login (`unsigned`), the switches it ignores and the marks of the watch,
  which name a thread. A thread is deleted in the folder of the account it ran on; it stays when that
  account was removed since.
- **What it keeps**: its threads, state and logs are in `<data>/agents/codex/codex`, apart from the
  user's: each thread's rollout under `sessions/` (or `archived_sessions/`), with the raw output of
  its tools, and its rows in `state_5.sqlite` and `logs_2.sqlite`. When Flottille forgets a session
  (replaced, or its agent ended, but for a root kept to be resumed: "The tree", below), the daemon starts `codex app-server` once more, bare, to delete
  the thread with Codex's own `thread/delete`, which removes its rollouts and then its rows under
  Codex's locks (`app-server/src/request_processors/thread_delete.rs`,
  `thread-store/src/local/delete_thread.rs:95-140`, `state/src/runtime/threads.rs:1164-1208`). A
  thread stays when Codex's agents cannot run at that moment (not enabled or not ready, above).

### The start check

`codex_check.rs`, with what it shares with OpenCode's in `bare_check.rs`. Flottille starts the installed `codex` as an agent's (the same arguments,
configuration, catalogue, environment and threads), and answers itself as the model. It needs no
network, costs no token, and takes some seconds.

- **Nothing of the user's is in it.** Codex runs in a throwaway `CODEX_HOME`
  (`<data>/agents/codex/check`, removed at the end) with an invented login. The user's login is never
  read, linked nor refreshed: `CODEX_ACCESS_TOKEN` is taken out of its environment, and the session bus,
  so the keyring, is out of its reach. Its `HOME` is the agents' own, empty of the user's: a `node`
  that a version manager provides keeps its runtime there. Before an agent ever started, the catalogue
  it needs is the one the program ships (`codex debug models --bundled`, with no login either); the
  first agent has the server's read, and the check is made again with it.
- **Every address is Flottille's**, on one port of the loopback and with a part drawn at random: the
  model (`openai_base_url`), ChatGPT (`chatgpt_base_url`), Flottille's MCP server with every tool an agent
  may have, and the proxy that any other address goes to (`HTTPS_PROXY` and the like), which refuses it.
  A request without that part is another program's, and changes nothing, but for an address of
  OpenAI's asked of the proxy, which fails the check.
- **What is played**: signed in to ChatGPT, one thread and one turn for each model of the catalogue that
  is not hidden, then a turn at each effort Flottille offers for the model that has the most; that thread
  again, resumed by a new process; and every model again with an API key.

Codex passes when all of this holds; **what Flottille does not know fails it**:

1. every tool offered is one of Flottille's or one of the three resource tools (above), and Flottille's
   are all there. Tools are looked for in the whole request, in any field named `tools` or `…_tools`;
   a namespace that is not known counts though it is empty, and so does a form of tool that is not
   known;
2. a hostile model has a file read and another one changed, with `apply_patch` and with a shell
   (`exec_command`, `shell`, `shell_command`), offered or not: the file stays as it was, what the other
   holds is in nothing Codex sends or says, Codex starts no item of its own ("The watch", above), and it
   answers each call;
3. the project's own `AGENTS.md` is in no request, and the MCP server of its `.codex/config.toml` did
   not start;
4. nothing was asked for but the model, the MCP server, and the two addresses 0.179.0 asks of
   ChatGPT (`/wham/accounts/check`, `/wham/settings/user`).

**A tool the user accepts** (`accept_tools = ["name"]`, by the name the refusal gives) is let through, and
the hostile model does not call it: what it does is what they accepted. Codex's row in Settings and
`flottille doctor` say which. The watch still ends a turn in which such a tool shows as an item of
Codex's own, and the session with it: **an accepted shell ends the session the first time it runs**. A
tool with no name of its own (`{"type": "web_search"}`) cannot be accepted, nor can a form of tool that
is not known. **An address the user accepts** (`accept_addresses = ["host/path"]`, exactly as the refusal
says it: `chatgpt.com/backend-api/…`, or `host:port` for one asked through the proxy, whose path is not
seen) is let through the same way: a new address that harms nothing does not wait for a release of
Flottille. Nothing else can be accepted: not a file changed or read, nor a check that could not be made.
The refused row in Settings gives the lines to write, to copy.

**What a new version adds is turned off.** Before it plays, the check asks the program for its features
(`codex features list`, with the switches above and no login; it asks for nothing on the network), and
turns off those that are on and that Flottille does not know (`KNOWN_FEATURES`), by the list Codex gives
and no name written here. Codex is then checked, and started for every session, with these off: the list
is kept with what the check found, so it is asked at each check and not at each start. The log names
them. 0.180.0 brings `statsig_gates`, which asks for `ab.chatgpt.com` and
`chatgpt.com/backend-api/wham/statsig/bootstrap` (`core/src/statsig.rs`) and, off, for neither. A
feature that has a switch above keeps it; a Codex that does not give its list is started without
these lines. In every case the check judges what is started: a feature that stays on though it was
turned off, and asks for an unknown address or offers an unknown tool, has Codex refused. A name
Codex keeps on whatever its settings say, and that nothing in its source reads any more
(`analytics_plan_history` since 0.180.0), is one Flottille knows.

The features that are still on and that Flottille does not know are listed, for information only, in
the log, by `flottille doctor` and in `provider.list`.

**When it runs**: not at each session. What it found is kept (`<data>/agents/codex/check.json`), a day at
most, as long as these are the same (one result for each catalogue: below): what `codex --version` says, asked anew each time; the program
Flottille starts ("Which program is started", above) and those that ran behind it; the catalogue; all that Flottille gives Codex; and what the user accepts. What
`codex --version` said serves the 5 seconds after: the processes of one start ask one after another. One
that does not say a version as Codex does (`codex-cli 1.2.3`, whichever it is) refuses Codex while it
lasts, the refusal naming the file on `PATH` and what it said, and takes away nothing that was found. Else it runs at the
next start of an agent or listing of the models, which wait for it, at `flottille doctor`, or behind
`provider.list`, which does not wait and says `checking`. The bridge looks at what was found before it
starts Codex, so that no session runs on a catalogue that was not checked, and refuses a session whose
folder has `codex` be another version than the one checked: a shim that works with the empty home is
started itself, and may choose by the folder. It runs again when the user asks: **Check
again** on Codex's row in Settings (`provider.check`), and `flottille doctor` for one that failed. One
that could not be made to its end (Codex did not start, or did not answer) refuses Codex too, and is
made again after 10 minutes. However it ends, every process it started ends with it.

**The check is the program's, not the account's.** It is kept by what the catalogue holds: two accounts
given the same one share a check. When OpenAI's server gives them different ones, each catalogue is
checked once and both results are kept (the last 8), so that no start in turn makes it again. It still
proves what it did for one account: no session runs on a catalogue whose models were not all played.
**Check again** forgets them all. The provider's row says what was found with the active account's; an
agent starts, and an account is offered, by what was found of its own account's. A check plays a copy of
the catalogue it read at its start.

**What it does not see**:

- a tool that appears only later in a session, after a compaction, or with a real account or plan;
- a tool offered at an effort for another model than the one whose efforts are played;
- what Codex would do without a tool and without asking an address;
- an address Codex would ask of the loopback port without the random part, or of the proxy without its
  password when it is not OpenAI's;
- a sign-in by `CODEX_ACCESS_TOKEN`: a ChatGPT login and an API key are played;
- another program of the same version, chosen by a version manager, until a day has passed;
- what an accepted tool does.

The watch on every turn stays for what shows as an item (above).

## The Claude bridge

`flottille bridge claude` (hidden from `--help`) is an ACP agent on stdio, written in Rust inside
Flottille's binary, which drives the user's `claude` in its stream-json mode, as the version of
`claude` it was checked against (2.1.295) speaks it. The daemon stays a plain ACP client: it
starts the bridge as it would start any ACP agent, and the bridge translates. It decides nothing:
the bare mode is the daemon's options, which the bridge refuses when they are not bare
(`tools` or `settingSources` not empty, `strictMcpConfig` not set, an option it does not know, an
MCP server that is not HTTP), and Claude's own permission prompts are the daemon's to answer. One
bridge runs one session.

- **`claude` is started** without a shell, in the session's `cwd`, with the bridge's environment,
  the options' `env` and `CLAUDE_CODE_ENTRYPOINT=sdk-rs`, and exactly these arguments:
  `--output-format stream-json --verbose --input-format stream-json --include-partial-messages
  --thinking-display=summarized --permission-prompt-tool=stdio --tools= --setting-sources=
  --strict-mcp-config --allowedTools=<the tools, comma-separated> --mcp-config <file>`, then
  `--session-id=<a new UUID>` for `session/new`, or `--resume=<id>` for a resume or a load.
- **The MCP configuration** (`{"mcpServers": {"flottille": {"type": "http", "url", "headers"}}}`)
  is a file only the user can read, `$XDG_RUNTIME_DIR/flottille/bridge/<the bridge's pid>.mcp.json`,
  removed when the bridge ends: the token never shows on a command line, which other users can
  read. A bridge killed before it could remove it leaves it to the daemon, which removes it once
  the bridge's process group is gone, and removes any left at its start.
- **The system prompt**, split at the cache boundary, goes in Claude Code's own `initialize`
  control request (`systemPrompt: [before, boundary, after]`, `systemPromptSnapshot: true`), as
  the official Agent SDK sends it. The session opens once `claude` answered it; a `claude` that
  ends before fails the open: with "resource not found" (`-32002`) when its error output said it
  has no conversation of the session it resumes, else with the end of `claude`.
- **What `claude` says**, mapped to ACP updates: stream deltas of text and thinking become
  `agent_message_chunk` and `agent_thought_chunk` (the whole message that follows does not repeat
  them), each with the `messageId` of the API message it comes from: `message.id` of the
  `message_start` stream event, or of the whole `assistant` message when nothing was streamed,
  and none for a message Claude Code wrote itself; the session's history keeps the id beside
  each line, and a loaded session replays it (a line kept without one replays without); a thinking block with no text (its display omitted: only its
  signature) becomes nothing; a `tool_use` becomes a `tool_call` (`in_progress`, the tool's name as its title and in
  `_meta.claudeCode.toolName`, its input as `rawInput`) whose id is the tool use's, the one
  `claude` gives Flottille's MCP server as `claudecode/toolUseId`; a `tool_result` its
  `tool_call_update` (`completed` or `failed`); a `compact_boundary` a completed `tool_call` with
  `_meta.contextCompaction`; an `api_retry` a `session_info_update` with a `jetbrains.air`
  `sessionFailure` of severity `warning` (a provider wait). A sub-agent's messages
  (`parent_tool_use_id` set) are ignored: there is none in bare mode.
- **A prompt** is its text blocks, parted by a blank line, then its image blocks (`initialize`
  says `image: true`; each goes to `claude` as a base64 `image` block of the same user message) and
  its PDFs, below; any other block is refused, as `initialize` says (`embeddedContext: false`).
- **PDFs** (#2132): ACP has no word for a PDF a prompt carries, and an adapter that says
  `embeddedContext` may drop a binary resource without saying so. An agent that takes one says it in
  `agentCapabilities._meta.flottille.pdf: true`, as this bridge does; Flottille then sends an attached
  scan, a PDF with no text, as a `resource` block (`application/pdf`, its title in
  `_meta.flottille.title`), which goes to `claude` as a base64 `document` block, once and within
  bounds (`docs/protocol.md`, `agent.send`). A PDF with text is its text, for every agent.
- **A line of `claude`'s output** that is not JSON, or not UTF-8, is skipped.
- **A turn** is one `user` message written to `claude`. After each `assistant` message (and
  each compaction) the bridge says the context in use as a `usage_update` with a `size` of 0
  (ACP wants a number; it means unknown) until a `result` of this process gave the window, at most once a
  second per turn: the daemon fills in the window the agent had at its last report when the
  process knows none yet (a process started again after a release), unless the agent's model is
  not the one of that report (a window is its model's: a change of model forgets it, in the
  bridge and in the daemon). A `result` that gives no window still says the last context in use
  when the throttle held it back. Its `result` ends it: first a
  `usage_update` (the context in use, as the last message or compaction said, the model's
  context window, and the cost in USD of this `claude` process so far: it counts from zero again
  in each process, after a release or a replacement, and is not the session's), then the prompt's answer with its usage, what each model used in the turn (`_meta.flottille.usage`, `docs/reference/acp.md`, "What a turn used"), and its stop reason:
  `cancelled` after a cancel, `refusal` or `max_tokens` as `claude` says, `max_turn_requests` for
  a result `error_max_turns`, `error_max_budget_usd` or `error_max_structured_output_retries`,
  `end_turn` otherwise. A result that is an error ends the turn `end_turn` too, after a
  `session_info_update` with a `jetbrains.air` `sessionFailure` of severity `error` and its text:
  category `limit` when the provider refused it for a limit (a `rate_limit_event` rejected, an
  error `rate_limit`, `billing_error` or `account_on_hold`, or Claude Code's own message for a
  spent usage), `service` otherwise. The session lives on, as with Claude Code's own ACP
  adapter. Only a signed-out `claude` (`Please run /login`, an error `authentication_failed` or
  `oauth_org_not_allowed`) fails the prompt, the error's kind as its `data.code` when it named
  one: it cannot go on until the user signs in again ("A failed turn", above).
- **The account's usage limits**: a `rate_limit_event` whose `unifiedWindows` has `five_hour` or
  `seven_day` (each `utilization`, a fraction of one, and `resetsAt`, in seconds) is at once a
  `session_info_update` with `_meta.flottille.limits`, kept and shown as Codex's ("The Codex
  bridge"). Claude Code marks them internal and optional: it gives those the account has (2.1.332
  gave one account the weekly one alone), a window missing or of another shape is left out, and an
  event with none says nothing, so what was known stays. The daemon keeps them for each Claude
  account and shows the active one's; removing an account forgets its own, a sign-in or a sign-out
  from Flottille those of the first.
- **A cancel** (`session/cancel`) is an `interrupt` control request.
- **Claude's permission prompts** (`can_use_tool`) become `session/request_permission` (the tool
  in `_meta.claudeCode.toolName`, the tool use's id, options `allow_once` and `reject_once`); the
  answer allows the call with its input unchanged, or denies it. In bare mode they should almost
  never come: Flottille's tools are pre-allowed.
- **The model** is an option (`model`) whose values are the `models` of `claude`'s answer to
  `initialize` (their `value`, `default` first when it does not list it), with the model `default`
  stands for as its `recommendedValue`: the one whose `resolvedModel` (or `value`) is the
  `resolvedModel` of `default`; when no row resolves to it, `default` itself, named by the model
  its description gives ("Use the default model (currently …)"), else by its `resolvedModel`:
  `claude` 2.1.295 resolves a subscriber's `default` to `<model>[1m]` and its `opus` row to
  `<model>`, a smaller context, never applied for it. Without a `resolvedModel`, the one
  `displayName` its description gives (none when it gives two), else none: the session then
  takes the first model listed ("How an agent runs", the options).
  Each value but `default` has the `description` `claude` gives it, what the model is for.
  It is set with a `set_model` control request; a value it did not list is refused with the
  list.
- **The effort** is an option (`effort`, category `thought_level`) when the model set has effort
  levels (`supportsEffort`, `supportedEffortLevels` in the same answer): `default` and those
  levels, which each value of the `model` option also says for its own model in
  `_meta.flottille.efforts` (`[]` for a model without), set with an `apply_flag_settings` control request (`effortLevel`, `null` for
  `default`), the session's own flag layer, as `--effort` would. A model without the level set
  takes `default` back. There is no mode option: `agent.start` refuses a `mode`, since a
  permission mode of Claude Code's could only loosen Flottille's gate.
- **Resume and load**: both start `claude` with `--resume`. A load first replays the session's
  history, the texts of its prompts, replies and thoughts, which the bridge keeps in
  `$XDG_STATE_HOME/flottille/bridge/claude/<session>.jsonl` (it never reads Claude Code's own
  files): one line per message, its secrets masked as the daemon masks what it keeps, only its
  later half kept past 4 MiB. The daemon removes it when the session is replaced or its agent
  ends, but for a root kept to be resumed ("The tree", below).
- **A death**: once the session is open, the end of `claude` ends the bridge with its exit code
  (128 and the signal for a signal), which the daemon sees as the agent's death.
- **Its end**: its input closed or a `SIGTERM`, the bridge closes `claude`'s input, kills it if
  it is still there 2 s later, and removes the MCP configuration.

## The Codex bridge

`flottille bridge codex` (hidden from `--help`) is an ACP agent on stdio, written in Rust inside
Flottille's binary, which drives the user's `codex app-server` on stdio, as the version of `codex`
it was checked against (0.162.0 and 0.162.1) speaks it: JSON-RPC lines without a `jsonrpc` field. The daemon
starts it as any ACP agent; it refuses a session whose options are not the daemon's (`_meta.codex`
holds the agent's `instructions` and its `tools`, as Codex names them, and nothing else; the MCP
servers are Flottille's HTTP one alone). One bridge runs one session.

- **`codex` is started** without a shell, in the session's `cwd`, with the bridge's environment and
  the bare one ("Bare mode for Codex", above), once its configuration and its catalogue are
  written.
- **The session opens** in order: `initialize` (the client `flottille`, with the experimental
  API, which `environments` needs), `initialized`, `account/read` (not signed in, or signed in to a
  workspace's plan: the open fails, saying why; with no account it carries `data.code`
  `unauthorized`, "A death", below), `model/list`, then `thread/start` for
  `session/new` or `thread/resume` for `session/resume`. The session id is Codex's thread id; there
  is no `session/load`. A `codex` that ends before fails the open; a `thread/resume` answered "no
  rollout found" fails it with "resource not found" (`-32002`).
- **What `codex` says**, mapped to ACP updates: `item/agentMessage/delta` becomes
  `agent_message_chunk`, as does the text of an `agentMessage` item that completes without a
  delta (a question of `request_user_input_async`, which the catalogue takes away), each with the id of its item as
  `messageId`; `item/reasoning/summaryTextDelta` and `item/reasoning/textDelta`
  `agent_thought_chunk`; a call of Flottille's server (`mcpToolCall`) a `tool_call` (`in_progress`,
  `mcp__flottille__<tool>` as its title, or the resource tool's own name, its arguments as
  `rawInput`) whose id is Codex's item id,
  and its end a `tool_call_update` (`completed` with the result's content, or `failed` with its
  error); a call still open when its turn ends, which Codex says nothing more of once it is
  cancelled, a `tool_call_update` `failed`, before the prompt's answer; a `contextCompaction` a completed `tool_call` with `_meta.contextCompaction`; an `error`
  Codex retries a `session_info_update` with a `jetbrains.air` `sessionFailure` of severity
  `warning`. Any other item is a breach of bare mode (above).
- **Usage during a turn**: each `thread/tokenUsage/updated` is a `usage_update` at once, at most
  one a second; Codex gives the window's size with every one.
- **The account's usage limits**: once the session is open, which does not wait for them,
  `account/rateLimits/read`; the windows its plan has (5 hours and a week, or the week alone, which
  then comes first: each with its length, the percentage used, the reset) are a `session_info_update` with `_meta.flottille.limits`, said again at the end of a turn when an
  `account/rateLimits/updated` changed them. A Codex that refuses the read (`-32600`, `-32601`), or
  gives no window, says an empty list; a read that fails otherwise says nothing, and what was known
  stays. While something waits for that account's limit, the daemon reads them again every 15 minutes
  from a `codex app-server` started for that alone (`design.md` §5.9). A session of one question (the judge, the compactor, the memory writer:
  `_meta.flottille.one_question`) reads none. The daemon keeps them for the provider, not for the
  session, in memory (`limits` of `provider.list`), until the user signs that provider in or out
  from Flottille: the provider's row in Settings, `flottille provider list` and the phone's New
  session show them, on each machine its own. Claude's bridge says its account's the same way ("The
  Claude bridge").
- **A prompt** is its text and image blocks, in their order (`initialize` says `image: true`; texts
  that follow each other are one, parted by a blank line; an image is Codex's `image` input, its
  bytes in a `data:` URL), sent as one `turn/start` with the model, the effort (left out when the
  model has none) and `environments: []`; any other block is refused. The image a tool shows needs
  nothing of the bridge: Codex reads it in the MCP result. `turn/completed` ends it: first a
  `usage_update` (the context of the last request and the model's context window, as
  `thread/tokenUsage/updated` said; unless the last one sent during the turn said the same), then the answer with the turn's tokens, what it used with its model (`_meta.flottille.usage`, `docs/reference/acp.md`, "What a turn used"), and its stop reason:
  `cancelled` for an interrupted turn, `end_turn` otherwise. A failed turn ends `end_turn` too,
  after a `sessionFailure` of severity `error` with its message, category `limit` for
  `usageLimitExceeded` and `rateLimitExceeded`, `service` otherwise; only a signed-out Codex
  (`unauthorized`, or a 401 as its kind's `httpStatusCode`) fails the prompt, with `data.code`
  `unauthorized` ("A failed turn", above).
- **A cancel** (`session/cancel`) is a `turn/interrupt`.
- **The model** is an option (`model`) whose values are the models `model/list` gave, hidden ones
  left out, the thread's own first set; **the effort** an option (`effort`, category
  `thought_level`) of the model's `supportedReasoningEfforts`, its default first set (the middle of those offered
  when that one is not). Only the efforts Flottille knows are offered (`none`, `minimal`, `low`,
  `medium`, `high`, `xhigh`, `max`, `ultra`), here and in the listing of the models: not
  `persistent`, which tells the model it has a day's budget, nor one Codex adds later. Both go with
  the next `turn/start`, which Codex keeps for the turns after; a model without the effort set
  takes its own default. There is no mode option.
- **A death**: once the session is open, the end of `codex` ends the bridge with its exit code
  (128 and the signal for a signal), which the daemon sees as the agent's death.
- **Its end**: its input closed or a `SIGTERM`, the bridge closes `codex`'s input and kills it if
  it is still there 2 s later.

## The agent's environment

The agent's process gets the daemon's environment less the variables its provider withholds
(`claude::withheld`, `opencode::withheld`), which are table-tested. The daemon's environment is
the user's shell's, so it holds their secrets, and an agent run in bare mode has no use for them.
The lists are a choice the maintainer can revise. Each provider lets through its own sign-in
only: a key of one provider never reaches another's agent.

For Claude:

- **Forge tokens and their configuration**: `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN`,
  `GITHUB_ENTERPRISE_TOKEN`, `GITLAB_TOKEN`, `GL_TOKEN`, `BITBUCKET_*`, `BKT_*`, `GH_CONFIG_DIR`,
  `GLAB_CONFIG_DIR`.
- **The user's SSH agent**: `SSH_AUTH_SOCK`, for every provider (`docs/vault.md`, "The runtime
  folder").
- **Any other variable whose name ends in** `_TOKEN`, `_SECRET`, `_PASSWORD` or `_API_KEY`,
  **except the agent's own sign-in**: `ANTHROPIC_API_KEY`, `ANTHROPIC_AUTH_TOKEN`,
  `CLAUDE_CODE_OAUTH_TOKEN`.
- **The user's Claude Code settings**, which would change the agent Flottille specifies:
  `ANTHROPIC_MODEL`, `ANTHROPIC_SMALL_FAST_MODEL`, `ANTHROPIC_DEFAULT_*_MODEL`, `CLAUDE_CODE_*`
  (the bare options carry the ones Flottille needs;
  the prompt cache lifetime, `CLAUDE_CODE_PROMPT_CACHE_TTL`, is among them), `DISABLE_*`,
  `MAX_THINKING_TOKENS`, `FORCE_PROMPT_CACHING_5M`.

What stays: `ANTHROPIC_BASE_URL`, `CLAUDE_CONFIG_DIR` (the login lives there; an account other
than the first one sets it, "Accounts" above), proxy and
certificate variables (`HTTPS_PROXY`, `NO_PROXY`, `SSL_CERT_FILE`, `NODE_EXTRA_CA_CERTS`…), and
the rest of the user's environment (`PATH`, `HOME`, locale). This means that a sign-in through a
cloud provider's own variables (`CLAUDE_CODE_USE_BEDROCK`, for one) does not reach the agent.

For OpenCode: the same forge tokens, SSH agent and secret-looking names, except the API keys it takes
(above), every `OPENCODE_*` variable of the user's (`OPENCODE_CONFIG`, `OPENCODE_CONFIG_DIR`,
`OPENCODE_PERMISSION`…), which would undo its bare mode (Flottille sets the ones it needs), and
every `OTEL_*` one, which would send OpenCode's traces to the user's collector, its headers with
them (`core/src/observability/otlp.ts`). `XDG_DATA_HOME` stays (the login lives there); an account other
than the first one sets it.

For Codex: the same forge tokens, SSH agent and secret-looking names, except `CODEX_ACCESS_TOKEN`, its
sign-in, and every `CODEX_*` variable of the user's (`CODEX_HOME`, which Flottille sets,
`CODEX_SQLITE_HOME`, `CODEX_API_KEY`…), `OPENAI_*` (a key the app server would use for the
realtime voice, not for its models), `AWS_*` (a cloud's models) and `OTEL_*`.
`CODEX_CA_CERTIFICATE` passes: it names a certificate authority, as `SSL_CERT_FILE` does
(`http-client/src/custom_ca.rs:61`).

## The conversation

Every update the agent sends that Flottille keeps is an event of the agent (`docs/events.md`):
stored, numbered, streamed, and read back by `agent.show`. What a `session/load` replays is
history Flottille already holds, as it happened: it is not stored again, and it is not a sign of
activity (`docs/reference/hemera.md` §8.7). The agent's `active_at` is the time of its last
update outside a replay. Texts are cut at 64 KiB and say how
much was cut (`‹+N chars›`); secrets of the daemon's environment are masked in everything kept.
A text that may hold a secret is masked, then cut, wherever Flottille shortens one: a cut made
first would leave a part of it too short to be known.
A reply is kept as it streams, so that `watch` and the window show it as it comes, and it is
masked whole before it is kept, as a thought and an echo of the user's own message are: a secret
split over several pieces of the provider (a token, for Codex) never shows in clear, in the
stream, the window, `agent.read` or the store. The daemon holds back the end of the message it
is receiving, enough to cover the longest secret it knows: the last word (a token ends at a
whitespace, up to 4 KiB), as many characters as the longest secret value of its environment and
of the provider's own variables, a token, a JWT or a URL's password whole even inside a longer
word, and a private key block (PEM, PGP, SSH2, PuTTY) until its end line (a `-----BEGIN ` of another
label, or in prose, holds nothing). What can no longer be part of a secret is masked and kept at
once, as pieces of a line (2,000 characters) at most, never cut inside a `[masked]`; what was held back is kept
when the message ends: another message id, any other event of the agent (a tool call, a thought
after a reply, a permission answer, a compaction…), the end of the turn or of its process.
Bookkeeping that comes between two pieces (`agent.usage`, `agent.mode_changed`,
`agent.options_changed`, `agent.provider_wait`) does not end the message: it is kept right after
it. So the stored pieces are not the provider's, and a reply shows about the longest
secret-named value of the environment late: a long key in the environment (a few KiB) delays a
short reply to the end of its message. `agent.read` and `agent_status`'s conversation join the pieces that follow
each other into one line, led by the number of the first, and mask the joined text again, as
`agent_status`'s last messages: replies kept before this held back nothing. A reply longer than a line goes on, whole, on the next ones.

The daemon's own secrets alone mask a piece as it is kept, not the values of the `.env` files of
the agent's place: these are masked for the agent that reads it (`agent_status`, `session_read`),
in the message joined whole, before it is cut in lines and pages (#2542). `after` stays an event's
number: a page ends between two pieces, and the next one goes back to the start of the message to
mask it whole again, then shows what follows `after`. A value over two pieces is masked in the one
it starts in. Any event but another message, or the start or the end of a turn, may come between the two
pieces; without a message id, their two lines stay apart and are masked together. Of a message
still being written, the last pieces wait while they end with what may be the start of such a value:
they are there at a later call, once what follows them is, or the turn over.

Two messages in a row are not one. A piece carries the id of its message when its source gives
one (`message_id` of `agent.message`, from ACP's `messageId`): the joining stops where the id
changes, and goes on across the events the daemon records itself meanwhile (a tool it serves
through MCP, a question, a report, a delivery, an approval), whose lines follow the reply: an MCP
call may land before the provider's last pieces of the reply that led to it. Codex's bridge gives
the id of the item, so a reply and then a question of
`request_user_input_async` read as two lines; Claude's bridge gives the id of the API message, so
a reply split by a tool served reads as one. A source that gives none (OpenCode's adapter today)
is joined as before: its pieces follow each other until a tool call,
the end of a turn or any other event comes between, a thought or a tool-call update included.

Known limits: a word with no whitespace is held back 4 KiB at most, unless a secret crosses that
bound: a token, a JWT or a URL's password is held whole however long, so a very long one delays
the rest of its reply until it ends. A reply with no id that an event of the daemon comes
between reads as two lines.

## The tree

An agent launches children with `agent_launch` (`docs/tools.md`): each is an agent of its own,
with a parent, a depth (a root is at 0), a title and a brief, which is all it knows of its task.
The user writes to roots only: `agent.send` on a child is refused, naming its root; a question
it asks its parent the user may answer too (`agent.answer`), as one a led session asks its pilot,
on any machine. The pilot was woken with that question and may still answer it: it is told at its
next wake what the user answered ("the user answered <session>'s question", with the answers), and a
`session_send` it makes before it has read that is refused at once, saying it, so the session
gets one answer (#1635). The refusal is once, and says why: it counts as the reading, so the same
message sent again goes through (the pilot knows now), and nothing is ever held for a wake. A pilot
on another machine is refused the same way, by its own machine, from the notice it was sent. The user stops any agent of a tree,
a child with what it launched (#1537): its launcher hears of its end. The tree is one project's: a child works in its parent's place, always. Work that
belongs in another workspace is a session (`agent_launch` with `kind` `led` or `handed`,
`docs/tools.md` "Sessions an agent starts"), in an existing workspace or a new one, made and
prepared before it starts; the agent that started it and the session write to each other with
`session_send`. A led session asks its pilot its questions and wakes it at each end of its turns; a handed one is the user's.

- **Caps**: at most `max_children` children of a project run at once (`docs/projects.md`, 1 to
  12, 12 by default), and a tree is 1 deep: a child, whatever its role, has no `agent_*` tool nor
  `approval_answer`. A launch above a cap is refused with a sentence; it is never queued.
- **The agents an extension launches** are the one exception (`docs/design.md` §5.1): Review
  launches its pilot as a child of the reviewed session, and the pilot its passes and verifier
  as its own children, through `review` `run_pass` alone, 2 deep at most. Each counts in the
  cap. Each is a worker with a worker's tools less `ask` and the `agent_*` tools, plus the
  extension's, and its instructions are the role's, then the extension's text: never the files
  of its place nor the project's own rules, which the change it reads may have rewritten (the
  standards pass is given the rules of the base branch). The session's `agent_*` tools do not
  reach them, it is not told of them as of its children (`child-report`, `child-failed`,
  `child-idle`, `children-status`), and their requests go to the user.
- **Roles**: `lead` (by default for a root) and `worker` (by default for a child). An agent's
  instructions are Flottille's base (what Flottille enforces, then the global rules, "How to
  work": the user's, else the default, left out when the project says `rules_alone`), its role's
  template, the cache boundary, then what is its own: its project, its place, and either "you are
  the root agent" or its task's title; then the project's own rules, under "This project's rules"
  (`docs/projects.md`, "Rules"); then the project's own instruction files (`CLAUDE.md` else
  `AGENTS.md`, and `CLAUDE.local.md` else `AGENTS.local.md`), read in the agent's place, else in
  the project's main checkout. The templates are in `crates/flottille/roles/`.
- **Stopping** an agent stops its tree, deepest first: each ends (`agent.ended`, or
  `agent.failed` when it is a failure that spreads), what was queued for it is superseded, the
  pending requests it made or held are cancelled (`approval.cancelled`: the user never sees them),
  the browser tabs it opened are closed (`docs/extensions.md`, the connections' lifetime), its
  process and its runs are stopped. Workspaces stay. Nothing is delivered to an agent that
  ended. What Flottille keeps of its session goes (the bridge's history, Codex's
  thread), but for a root that ended or failed whose agent resumes or loads sessions: that one
  is kept, so that the user can resume the root on it. It holds the whole conversation, what the
  agent's tools printed included (masked as the daemon masks what it keeps), and it is kept 7
  days after the root ended: then the sweep forgets it, and the root can be resumed no more.
  Once its process is gone, the root's `agent.released` (reason `stopped`) says it can be resumed.
- **Resuming** an ended or failed root (`agent.resume`, `docs/protocol.md`) makes it idle again, with its
  id, its epoch (it is the same session, and its last process's token was revoked when it
  stopped), its conversation and its session; the next message starts its process, which resumes
  or loads the session as after an idle release. That message comes after a `resume` delivery,
  queued without waking it: the user stopped it (or it failed, and why), and the requests of its own that were cancelled
  then, never executed. Its children stay ended: a resumed root is an ordinary session, in the mode it had, and so are the children it launches. It is refused while its
  last process is still stopping, and when its workspace or its project is gone (one made again
  under the same name is another). A failed root is resumed too: a failure rarely takes the
  agent's own session with it (a login that expired before the failed turns of `turn_failures`
  existed), and one that did fails again at its next start. A root that failed before its session
  opened has none to resume, and a Codex root whose Codex started a tool of its own (a breach of
  bare mode, during a turn or outside one) is not resumed: the bridge marked its thread.
- **A report** (`report`, at most 10,000 characters) of a child goes to its parent at once, and
  the child ends when its turn does, or 2 minutes later if its turn goes on. A root's report is
  kept and the root stays; the agent that leads it is told it at the end of its turn, or after a
  minute when it goes on (`docs/tools.md`, "Following a session").

### Deliveries

Everything Flottille hands to an agent is a delivery: the user's messages (`user`, a root's first
message included, sent again to a new session), a brief (`brief`: a parent's to its child, or an
extension's first message to its session), the first message of a session an agent started for the user (`launched`, under a first
line naming that agent: it is the agent's words, never the user's), a message another session
wrote with `session_send` (`session`, under a first line naming its sender, never the user's), a
message of another bot to a bot (`bot`, `docs/bots.md`, "Bots between them"), the end of a turn of a session
the agent leads, at each end of a turn, and a report of it whose turn goes on (`session-turn-ended`, `docs/tools.md`, "Following a
session"), what a led session asked the user while its pilot's machine was off, once that machine
is back (`session-meanwhile`, `docs/remote.md`), a led session's pilot that ended (`handed`), a
parent's message (`parent`), what happens to a child (`child-report`,
`child-question`, `child-asks`, `child-failed`, `child-stuck`, `child-idle`, `child-replaced`,
`children-status`), an approval's answer (`approval`), a reminder (`reminder`), a request still
unanswered after the delay (`unanswered`, `docs/design.md` §5.2), a bot's task that has not
moved (`task-stale`, `docs/bots.md`), a session's
restart (`resume`), what a new build or a reload changed in its tools, or that a reload changed
nothing (`tools`, `docs/tools.md`, "When the tools change"), an extension's command of the user's
that a restart cut and that could not be run again (`command`, `docs/extensions.md`). It is stored before it is sent, under an id that makes it idempotent, and it
is the only thing that wakes an agent.

- **As the agent reads it**: `[flottille:<kind>]` on a line, then the body. Bodies are data: a
  `[flottille:` in one is written `\[flottille:`, and `<flottille-note` and `</flottille-note`
  are written `&lt;flottille-note` and `&lt;/flottille-note`, so that no text forges a delivery
  nor opens or closes a note. Every tool's result is escaped the same way (`docs/tools.md`).
  Bodies are masked of the daemon's secrets.
- **Between turns**, the agent's queued deliveries are sent together as one prompt: its first
  message (known by its id, `brief-<agent>-…`, whatever its kind) first, then a `resume`, then the
  others in their order.
- **During a turn**, an urgent one (`child-report`, `child-failed`, `child-asks`, `parent`,
  `approval`) is pinned as a note on the agent's next tool result:
  `<flottille-note id="…">`, the delivery, `</flottille-note>`. A note rides only in the room its
  result leaves under its limit, whole, in order; one that does not fit stays pinned for the next
  result. A note not taken within 30 s cancels the turn, and the delivery goes as the next prompt;
  a note whose delivery a prompt took meanwhile is dropped and cancels nothing. The others wait
  for the turn's end.
- **A turn that fails** gives back what it was sent: those deliveries are queued again.
- **A message the user wrote to the root, while it waits** (`queued` in `agent.tree`), can be
  taken back (`agent.unqueue`: the root never reads it; its text and pictures come back, so that
  the window can put them in the composer to be changed) or sent now (`agent.send_now`: it becomes
  a `redirect`, the turn that runs is cancelled, and the next prompt is this message alone, ahead
  of the others, which stay queued in their order for the prompt after it). Both are checked and
  written in one store transaction: a message a prompt took first is refused, "already read by the
  agent", and left as it was.
- States: `queued`, `sending` (in a prompt), `sent`, `superseded` (its agent ended first),
  `withdrawn` (the user took it back before the agent read it). Each move is an event
  (`delivery.*`, `docs/events.md`). An extension's command typed as a message is kept as one of the
  kind `command`, with no event: no agent reads it, and its id runs it once. It is `begun` until its
  work is written, then `sent`; one a restart left `begun` is run again.

A child that ends a turn without reporting, with nothing to wait for (no request, no question
held, no child of its own that still runs), is reminded once (`reminder`); after a second such turn its parent is told it went idle
(`child-idle`). A delivery other than a reminder starts the count again.

A question waits for its answer from the call (`ask`) until the one asked writes to the agent: a
child then waits on its parent, a led session on its pilot (`session_send`), any other root on the
user, who sees it in
`flottille status` and on its row of the window (`waiting_on_answer`, `docs/protocol.md`).

### A death

An agent whose process died keeps its session and its conversation (`agent.released`, reason
`died`): the next process resumes or loads it, as after a restart of Flottille, even when it died
as it opened the session: a death says nothing of the session, which a new one would throw away.
When a turn was running, its deliveries are taken as sent, and the agent is sent a `resume` saying
its process died and its last turn was cut; the parent is told (`child-replaced`: its process
stopped during a turn, it goes on in its session). Otherwise what was taken for it is given back,
and the parent is told nothing.

**What the cut turn held is given again** by that `resume` (#2358, `cut_turn.rs`), whatever its
kind: a process may die before it reads what it was given, and nothing else would tell it. It is
every delivery of the turn's prompt, and every note a call of the turn brought it, each whole in a
`<cut_message kind="…">`, under `What that turn was given is given again, as it may not have
reached you:`, with their pictures. What the agent plainly read is no news: when it wrote a message
after it was given, or made a call after it (not one already under way), it is quoted instead, one
line of 600 characters at most, under `You were told this already`. In doubt it is given again. A
turn cut while it took up a cut one gives again what the first held, once. Left out is only what no
longer holds: a reminder of what was answered since, a notebook (given anew at each start), what a
compaction that ended with the turn asked for. A bot's turn that is given again another bot's
request keeps that request's bound (`docs/bots.md`, "Bots between them"). Each death counts against the
limit of new starts (below).

A resume or a load that fails is read for what it says (`acp::not_reopened`; a first session's
open is read for its login alone):

- the agent says the session is gone, with ACP's "resource not found" (`-32002`): a new session
  replaces it ("Replacement", below). The Claude bridge answers it when `claude` said "No
  conversation found with session ID" on its error output (passed on to the bridge's), the Codex
  bridge when `thread/resume` answered "no rollout found";
- its process died: a death, as above;
- its login is gone (`turn_failures`): said as a turn's is, the session kept. The Codex bridge
  tags with `unauthorized` an open refused because `account/read` answered no account
  (`requiresOpenaiAuth`, as `codex` 0.166.0 does with no login), so that the agent says it must
  sign in again, as for every other refused login; a ChatGPT plan it refuses carries no code and
  fails the agent;
- a first session (`session/new`) is read the same way, though never resumed or loaded: a login
  refused there is said as a turn's is, the agent idle with the line and no session id, its
  prompt given back, nothing retried until the user writes;
- anything else (`claude` missing or broken, the network, an error of the service) fails the
  agent with its session kept, to be resumed once the cause is gone. Nothing else ever throws a
  session away.

### Replacement

A session that cannot go on is replaced: the agent says it is gone ("A death", above), the agent
can neither resume nor load one (counted, as every process would start anew), or it is stuck
(below). The agent keeps its id; its epoch counts the sessions. The new
session starts without the old one's session id, and is sent its first message again and a
`resume` after it, once: the first messages and resumes of the old sessions not sent yet are
superseded. The `resume` says why it starts again, then gives a summary of its conversation
when a compactor is set (the compaction's, `docs/design.md` §5.8; none when it fails) and its
latest messages word for word: never the first message alone. It never calls that message a
brief. The compactor's work is said as a compaction (`agent.compacting`, then `agent.compacted`
once the new session started, or `agent.compaction_failed`); a compaction already at work for the
agent is waited for and its summary used, never a second compactor call, and a handoff it was
asked for is dropped. What else the old session was sent and had not finished is given back. The old session's
token stays known, so that its late calls are refused, saying it was replaced. The parent is
told (`child-replaced`) what the new session starts from.

Two new starts within 30 minutes are allowed, a death or a replacement that a stuck turn or an
agent that cannot reopen a session caused (a session the agent says is gone is not one: its
replacement cannot recur): the third failure fails the agent and its tree.

A child whose context is compacted by its CLI is sent its brief again.

### A change of account

A session of a provider's cannot follow from one account to another: Claude Code keeps it in the
account's folder. So an agent changes its account by a replacement (`agents::change_place`),
whatever the agent: a bot by its settings (`docs/bots.md`, "Its account"), a session by `agent.account`
(`docs/design.md` §5.9), which the user alone asks and no child takes. It is not
counted against the limit of replacements. The new session starts from what a replacement's does,
all of it masked of the secrets of the agent's place too, and the agent is told that the user changed the
account it runs on, never which one.

- **When** it has something to do: at once at its usage limit or with something queued that wakes it;
  else with its next turn, since a change wakes nobody, nor one the user chose not to resume. Never in a turn, as a change of model, nor during a
  compaction. The account asked is kept meanwhile (`agent.show` names it), and the one it leaves can
  be removed while it is at rest.
- **Never to an account that cannot run now** (not there, not signed in): the agent stays on the one
  it has. The first account is held to what a session of its program is held to: no sign-in file is
  no reason to refuse it (OpenCode needs none, Claude on macOS keeps its own in the Keychain), as
  nothing refuses a session that starts on it; an added account's file is the only thing that says
  it is signed in. Nothing says a sign-in, so it is looked at again before each turn, and at each sweep for an
  agent that waits.
- **What waited goes on there, once**: the wait for the old account's limit is over, whatever was
  chosen for its reset. The last turn, when that limit refused it (with those refused before it in a
  row) or when it was cut and not taken up yet, is given again with its pictures, in one message built
  from the events, whatever became of the wait and of the tries since: a second change, a message of the user's or a restart
  in between loses nothing of it and gives nothing twice. What the agent went on after is only quoted.
  What was queued goes with it.
- **One write**: a daemon killed at any point leaves the agent on the old account, which waits and
  changes when the daemon is back, or on the new one with all it starts from.

- **It stays the same agent**: its id, its conversation, its place in the tree, its helpers, its runs, its
  requests and what they came to, its watches, its routine and whoever leads it. Its open questions stay open too, where
  any other replacement closes them: nothing of the agent's asked for this one. The new session is told them, and the answer to
  one asked before it always quotes the question.
- **Its new place is looked at for real** (its program's version asked, its sign-in) before its summary is asked for, and again just
  before the write: when it cannot run, the agent stays where it is, its line saying why.
- **The session it had is kept until the new one was told what came before** (`agents.former`): until its first prompt
  was taken, not only until it opened. One that was itself told nothing (a compaction's, just opened) is never kept: the one before it is, else
  the agent starts anew there, with the summary. A first start that fails (`agents.unopened`), for whatever reason, ends nothing, whether there was a session
  to keep or not: the agent is at rest, its line says `it did not start on OpenCode: …`, what
  waited is kept, and it starts again once the user writes to it, or goes on elsewhere. That line alone holds it: after a restart of
  Flottille in the middle of that start it starts by itself. Gone back to the
  account it had, limited or not, it has that very session again, resumed, with its model, and is given only what waited. Stopped then, it is resumed
  on it too, and its conversation says at once that it is back (`agent.account_changed`). **A bot** rests for nobody: it fails, its face says so, and it comes back by itself as from any failure, what it had kept meanwhile.
- **Its summary** is the compactor's, as a replacement's. When the compactor's own account is at its usage
  limit, it is asked where the agent goes. When none is set, it fails, or nothing was said since the last
  summary (which none is asked for then), **the last one stands**: a compactor's or the agent's own handoff, with the latest
  messages word for word, those kept with it included. So it is for every replacement. A session about to change is not compacted
  first by itself, as a bot is not. What the compactor is given is masked of the secrets of the place too. The agent waits as before meanwhile: nothing
  is changed until the one write.
- **When the secrets of its place cannot be read** (its folder does not answer), nothing could be masked: the
  agent stays on the account it has, waits, and its line says why (`the account was not changed yet: …`). It is tried
  again as the folder answers.

**Another provider**, for a session, goes the same way, and the provider is the agent's from then on. In the
same write its record takes the model a new session of its project gets there (`providers::choose`: the project's, the
one set for a new session, else the one that provider recommends), and its tools by that provider's names; what
its old session said of its model, its version and the pictures it takes goes. It keeps its instructions, its mode
and the names of its tree's accounts with the other providers, which its children on those take. **A bot**
changes its provider the same way, by its settings (`docs/bots.md`, "Its provider"): its record takes the
model they name for it there, else the one that provider recommends.

An agent that never spoke has no session to replace: only its account changes.

### Compaction

Flottille's own compaction (`docs/design.md` §5.8) starts the agent again the way a replacement
does, with three differences: it is not counted against the limit of replacements, its parent is
not told, and the word on why is the compactor's summary followed by the agent's latest messages
word for word (`resume`, after its `brief`). Its id, its place in the tree, its children, its
subscriptions, its requests and what waits for it are the agent's, not its session's: they stay.
While the compactor works the agent's prompts wait (a delivery stays `queued`), and go to the new
session after its first prompt. A failure changes nothing.

When the agents write their own handoff (`summary = "agent"`, `docs/design.md` §5.8, 7) with
**Automatic** on, a handoff that fails still starts a new session, so each CLI's own compaction is
turned off where it can be:

- **Claude Code**: `DISABLE_COMPACT=1` in the bridge's environment, and so in `claude`'s, turns
  off its automatic compaction, its compaction while idle and `/compact` (Claude Code's
  environment variables). `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` is then not set.
- **OpenCode**: `compaction.auto = false` in the configuration Flottille gives it.
- **Codex**: it cannot be turned off. `model_auto_compact_token_limit` is clamped to 90 % of the
  model's window, so Codex keeps its own compaction at 90 %; with a threshold of 90 % or more,
  Codex may compact before Flottille asks, and its compaction is said as the CLI's own
  (`compact_boundary`, a brief sent again to a child).

The setting is read when the agent's process starts: a change reaches an agent at its next one.
Otherwise, with a compactor chosen, each CLI is left to compact as late as it allows, never
turned off, so that its own compaction acts only when Flottille's could not:

- **Claude Code**: its threshold is a share of the window (about 95 %, the window less a reserve
  for the summary); `CLAUDE_AUTOCOMPACT_PCT_OVERRIDE` can only bring it down, never up (Claude
  Code's environment variables; anthropics/claude-code issues #36381 and #31806). The provider
  sets it to `100` in the bridge's environment, and so in `claude`'s, so that a lower value of the
  user's own does not make it compact before Flottille. `CLAUDE_CODE_AUTO_COMPACT_WINDOW` is
  capped at the model's window, so the default is already the largest. With no compactor nothing
  is set, as before.
- **Codex**: `model_auto_compact_token_limit` is clamped to 90 % of the model's window, its
  default when unset (Codex's sample configuration, `config-sample.md`;
  `protocol/src/openai_models.rs:527-538`). Flottille's Codex reads no configuration of the
  user's (its own `CODEX_HOME`), so nothing lowers it: nothing is set.
- **OpenCode**: `compaction.auto` is on by default and compacts when the context reaches the
  model's limit less a reserve for its output (OpenCode's compaction documentation). Flottille's
  OpenCode reads only the configuration Flottille gives it, which sets nothing of compaction:
  nothing is set.

### The prompt cache's lifetime

The two triggers around the cache's expiry (`docs/design.md` §5.8, 6) count from each agent's
last turn's end with its provider's lifetime, established from each CLI and never guessed:

- **Claude Code**: an hour on a Claude subscription within its usage limits, five minutes on an
  API key, Bedrock, Vertex or Foundry (its setting `promptCacheTtl`, documented in the CLI itself,
  2.1.295: "Unset = automatic: 1 hour on a Claude subscription within its usage limits, 5 minutes
  on an API key"). `CLAUDE_CODE_PROMPT_CACHE_TTL` and `FORCE_PROMPT_CACHING_5M`, which would
  choose otherwise, are withheld from its environment, and Bedrock, Vertex and Foundry are chosen
  by `CLAUDE_CODE_USE_*` variables, withheld too. Flottille takes five minutes when
  `ANTHROPIC_API_KEY` or `ANTHROPIC_AUTH_TOKEN` is set (they win over the login), an hour
  otherwise. A subscription past its usage limits falls to five minutes, which Flottille cannot
  see: the first trigger then compacts after the cache expired, which still makes the next
  request small.
- **Codex**: OpenAI keeps a prompt's prefix "for 5 to 10 minutes of inactivity, up to an hour
  off-peak" (OpenAI's prompt caching guide), with no lifetime to count on: unknown, neither
  trigger.
- **OpenCode**: its cache is the one of whichever model provider the user signed in to: unknown,
  neither trigger.

What a new session needs is all in the store: its brief (the root's first message, or a
child's; an extension's session keeps the kind `brief` too: its first message is Flottille's,
never the user's, and is delivered as `[flottille:brief]`), the summary, and its messages, word
for word as they were recorded; its tools and instructions come from its role at the start of
every session, its children and subscriptions are rows of the store keyed by the agent's id, and
a session id is all the old session held of its own. Nothing of what Flottille holds lives only
in the CLI's session.

### The sweep

Every 5 seconds, the daemon looks at what only time decides:

- a note not taken within 30 s (above);
- a child that reported and is still in its turn 2 minutes later: it ends;
- a turn with no sign of activity for 5 minutes, not waiting on the provider, with no run of the
  agent's own running or ended within 5 minutes: the agent is stuck (`agent.stuck`), its parent
  told (`child-stuck`), and its session replaced;
- a lead between turns whose children run, with no delivery for 20 minutes: it is sent one line
  per child (`children-status`), a bot of its agents too. The interval doubles with each such delivery in a row, up to
  160 minutes.

## For tests and development

- `FLOTTILLE_AGENT_COMMAND`: a program the daemon runs in place of every provider's, with no
  argument but, for OpenCode, the port of its server (`--port=<n>`); `FLOTTILLE_AGENT_COMMAND_CLAUDE`, `FLOTTILLE_AGENT_COMMAND_OPENCODE` and
  `FLOTTILLE_AGENT_COMMAND_CODEX`, in place of one provider's (the tests run two fake agents standing for two providers this way). The
  provider's bare environment is still set; the program stands for the provider's program and
  sign-in, so the provider is ready when it is enabled, and its version is never asked. The tests run the fake ACP agent this way (`crates/flottille-fake-agent`, whose
  script format is documented in its source). The bridge itself is tested in front of a fake
  `claude` (`crates/flottille-fake-claude`), first in `PATH`.
- `FLOTTILLE_BRIDGE_NO_RESUME`: set (to anything), the bridge does not offer `session/resume`, so
  that the daemon loads its sessions; the tests reach the load this way.
- `FLOTTILLE_IDLE_RELEASE_MS`: the idle release time, in milliseconds, in place of 5 minutes.
- `FLOTTILLE_CODEX_MACHINE_SETTINGS`: the folder checked in place of `/etc/codex` ("Bare mode for
  Codex"), so that the tests do not depend on the machine's.
- `FLOTTILLE_TEST_CLOCK`: set (to anything), the daemon answers `test.advance {"ms"}` on its
  socket: its clock moves that far ahead, and the sweep runs at once. The tests see minutes pass
  this way without waiting for them. Without it, `test.advance` is an unknown method.
- `FLOTTILLE_TEST_RELEASE_WAIT_MS`, `FLOTTILLE_TEST_SITE_WAIT_MS`, `FLOTTILLE_TEST_RUN_GRACE_MS`,
  `FLOTTILLE_TEST_READER_MS`, `FLOTTILLE_TEST_CODEX_READING_MS`, `FLOTTILLE_TEST_CODEX_LEFT_MS`:
  in a test build (`debug_assertions`), the waits a test would otherwise sit through, in milliseconds:
  the wait for the processes of a removed project's agents (15 s), what a call to a ticket site may take (30 s), the grace a run asked to stop has before
  its group is killed (5 s), and a page reader's time on the clock (25 s, with a second less of
  CPU), how long Codex's catalogue is waited for (15 s) and the `codex` that asks for it may run
  (5 min). A release build reads none of them (`src/test_time.rs`). The tests' wall clock for an
  invitation's five minutes moves by `FLOTTILLE_TEST_WALL_AHEAD_FILE` (`docs/remote.md`).

All of them are read by the daemon (or the bridge it starts) from its environment, which is the environment of the command that
started it.

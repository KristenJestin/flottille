# Reference: MCP as of late 2026, and how Flottille's two doors use it

Flottille serves MCP twice. The **agent door** serves the tools of the agents Flottille runs, over
Streamable HTTP on `127.0.0.1`, with one bearer token per agent. The **pilot door** is
`flottille mcp`, on stdio, for an agent running outside Flottille. This file records what the
protocol and the main client (Claude Code, which Flottille's own Claude bridge drives in its
stream-json mode) do today, and the rules both doors follow because of it. Checked in October 2026.

## 1. The protocol

- **Current revision: 2026-07-28**; the previous one is 2025-11-25. The main changes:
  - **Stateless**:
    - the `initialize` handshake and the `Mcp-Session-Id` header are gone;
    - every request carries its protocol version and the client's capabilities in `_meta`;
    - servers must answer `server/discover`;
    - state across calls goes in server-minted handles passed as ordinary tool arguments.
  - **Notifications**:
    - `subscriptions/listen` replaces the HTTP GET stream and `resources/subscribe`;
    - `ping` and `logging/setLevel` are removed.
  - **Multi round-trip requests**: a server that needs more input returns
    `resultType: "input_required"` instead of sending its own requests (elicitation, sampling,
    roots). Every result now carries `resultType`.
  - **Tasks** have left the core for an extension (`io.modelcontextprotocol/tasks`).
  - **List caching**: `tools/list` should come in a deterministic order, and list results carry
    `ttlMs` and `cacheScope`.
  - **Streamable HTTP**:
    - POST requests carry `Mcp-Method` and `Mcp-Name` headers;
    - there is no stream resumability any more: a broken stream means the client re-issues the
      request.
  - **Deprecated**: Roots, Sampling, Logging, and the old HTTP+SSE transport.
- **Clients speak both revisions.** Claude Code has two runtimes:
  - v1, on TypeScript SDK 1.x, speaks 2025-11-25 with `initialize`;
  - v2, on SDK 2.0, adds 2026-07-28.

  It picks one at startup and still uses v1 in many sessions. **A Flottille server must accept
  both.**
- **`rmcp`** (the official Rust SDK) is at 3.7.0 (22 October 2026). It handles 2026-07-28 peers,
  `server/discover`, and the `initialize` fallback (`LATEST_WITH_INITIALIZE`). It also offers
  cancellation of abandoned calls, a non-blocking stdio transport, and per-request tool schemas.
  Use the current 3.x.

Sources: [changelog 2026-07-28](https://modelcontextprotocol.io/specification/2026-07-28/changelog),
[rmcp releases](https://github.com/modelcontextprotocol/rust-sdk/releases),
[Claude Code MCP documentation](https://code.claude.com/docs/en/mcp).

## 2. What Claude Code does with a server's tools

| Behaviour | Value |
|---|---|
| Tool search | On by default: MCP tools are **deferred** and found through a `ToolSearch` step. `ENABLE_TOOL_SEARCH=false` loads them upfront; `ENABLE_TOOL_SEARCH=auto` (or `auto:N`) loads them upfront while their definitions total under 10% of the context window (N percent), and turns search on at that size or more. `_meta["anthropic/alwaysLoad"]: true` on a tool loads that tool upfront; `"alwaysLoad": true` in a server's own entry of the configuration (`.mcp.json`, `--mcp-config`) loads all that server's tools upfront whatever `ENABLE_TOOL_SEARCH` says (it also makes startup wait for the server's tools, 5 s at most) |
| Description cut | 4,096 characters for an upfront tool and for server instructions; 16,384 for a deferred tool. Only the text before the cut is seen |
| Tool name | the full name `mcp__<server>__<tool>` must stay under 128 characters, or the tool is dropped |
| Text result kept in context | up to 50,000 characters, and 25,000 tokens (`MAX_MCP_OUTPUT_TOKENS`, warning at 10,000). Above that, the result is **saved to a file** and replaced by its path. `_meta["anthropic/maxResultSizeChars"]` on a tool raises its threshold, up to 500,000 |
| Error result (`isError`) | over about 11,000 characters, only the first and last 5,000 are kept |
| `readOnlyHint` | read-only calls run in parallel |
| `idempotentHint` / `readOnlyHint` | a call pending when a connection closed may be repeated once |
| Long calls | a call still running after 2 minutes moves to a background task |
| `_meta["anthropic/requiresUserInteraction"]: true` | shows the tool's permission prompt on every call; with `--permission-prompt-tool` (non-interactive mode) the prompt tool's `allow` is turned into a **deny** (`MCP tool requires user interaction; not supported via --permission-prompt-tool`) |

## 3. Tool design: what the guidance agrees on

From Anthropic's [Writing effective tools for agents](https://www.anthropic.com/engineering/writing-tools-for-agents)
and the 2026 practice around it:

- **Few tools, built for the job**: not one tool per endpoint. Merge steps that always go
  together, and tools that are near-duplicates, behind an `action` or a detail parameter. Every
  tool listed costs context on every request (100 to 500 tokens each). Around 15 tools is a
  comfortable ceiling for one agent. Anthropic's own line for tool search
  ([Advanced tool use](https://www.anthropic.com/engineering/advanced-tool-use)) is more than 10
  tools or 10k tokens of definitions: below both, loading everything upfront is the right call;
  past them it is a choice, which Flottille makes on purpose (§4, "The budget": two guards of
  its own, 40 tools and 20k tokens, and no tool shortened to fit them).
- **Names are a namespace**: prefixes by family (`fs_`, `commands_`, `agent_`), parameters that
  cannot be misread (`agent_id`, not `agent`).
- **Descriptions for a new colleague**:
  - say what the tool does and when to use it rather than another tool;
  - say its side effects and when it refuses;
  - put the important part first;
  - a few hundred characters, rarely more than 1,000 (guidance, not a limit to trim to: a tool
    keeps the text it needs, §4 "The budget"). The hard limit is Claude Code's: it cuts a tool
    description that loads upfront at **4,096 characters** (2,048 before v2.1.296; 16,384 for a
    tool found through tool search), and Claude sees only the text before the cut
    ([MCP](https://code.claude.com/docs/en/mcp), "Scale with MCP tool search"). A test holds
    every description under 2,048, the older figure, so no version cuts one, and the important
    part goes first;
  - where an argument is easy to get wrong, one or two valid calls, written in the description
    (MCP has no field for the API's `input_examples`);
  - a parameter that asks why a call is made (`why`) asks for **one sentence**, never the
    model's reasoning.
- **High-signal results**: names rather than opaque ids, no low-level fields. A concise default
  with more detail on request. Pagination and limits with defaults, and the way to get the
  next part written in the result.
- **Errors that say what to do next**, with a valid example, never a trace.
- **Measure**: real tasks in an agent loop. Count calls, tokens and errors, and read the
  transcripts.

## 4. Rules for Flottille

### Both doors

1. **Accept 2025-11-25 and 2026-07-28.** Answer `server/discover`. Never depend on a protocol
   session: identity is the bearer token (agent door) or the process (pilot door), and state
   across calls lives in Flottille's own handles (run ids, request numbers, agent ids, event
   sequence numbers).
2. **A role's tool list, deterministic order.** The list is part of the prompt cache: it
   changes only when the role's does, and the agent door then says `listChanged`
   (`docs/tools.md`, "When the tools change"). The pilot door's list is fixed.
3. **Use no deprecated feature**: no roots, sampling, logging or elicitation. A tool never asks
   for input mid-call; what needs the user is a delivery, later. **MCP tasks** (the
   `io.modelcontextprotocol/tasks` extension, which Claude Code is starting to support) are not
   used: a call that outlasts its wait answers with a run id and is read again, which is what
   `run` and `run_status` do. **`anthropic/requiresUserInteraction` is never set**:
   in a non-interactive session with a permission prompt tool, which is how Flottille drives
   `claude`, it turns every call of the tool into a deny.
4. **Every tool has `title`, a short description following §3, and annotations**:
   - `readOnlyHint` on reads;
   - `idempotentHint` where a repeat is harmless;
   - `destructiveHint` on writes and stops.
5. **Results fit in context.** A tool's normal result stays under 40,000 characters. Pages and
   tails have defaults below that, and the result says how to get the next part. A tool whose
   result can legitimately be larger declares `anthropic/maxResultSizeChars` with its real
   maximum. Error texts stay under 2,000 characters.
6. **Text first.** The result's text is what the model reads. Structured content is added only
   where a client uses it.

### Agent door

7. **Every tool loads upfront.** An agent in bare mode has nothing but Flottille's tools, so it
   must see them without a search step:
   - `_meta["anthropic/alwaysLoad"]: true` on every tool;
   - `"alwaysLoad": true` on the server's entry in the bridge's `--mcp-config`;
   - `ENABLE_TOOL_SEARCH=false` in the agent's environment.

   All three: the entry gives `claude` the server's type, URL, token header and `alwaysLoad`, and
   the variable, which the bridge passes to `claude` from the bare options' `env`, keeps search
   off. Any one keeps the tools upfront; together, a change in `claude`'s defaults (an
   `ENABLE_TOOL_SEARCH=auto` default, say) does not defer them.
8. **A result saved to a file is lost.** An agent in bare mode has no tool to read Claude
   Code's `tool-results` files. Rule 5 is therefore a hard limit here: fs_read pages, search
   results, command tails and agent conversations are cut and paged below the threshold, never
   above it. The reads whose full result can be long (`agent_status` for all the children,
   `forge` and `tickets` `show`) answer **short by default**, with the way to ask for the rest
   written in the short result.
9. **The tool list depends on what the agent can do**, and changes only when that does (a forge
   or a tracker declared or gone, a new version: `docs/tools.md`, "When the tools change"):
   - a child gets no `agent_*` tools, whatever its role;
   - only a root gets `approval_answer`;
   - every agent gets `ask`, whose description says where its question goes for it (its
     parent, its pilot or the user).

   - `forge` is listed to every agent whose project's repositories declare a forge, `tickets`
     to every agent whose project declares a tracker, in `main` as in a workspace, and
     `workspace` to every agent: the same tools wherever it works. A tool that could only refuse
     is not listed: without a forge or a tracker there is nothing for them to read or write.
     Listing grants nothing: each call goes through the gate's classes and the session's mode
     (`docs/tools.md`, "The gate"). In `main` they name the workspace they act on (`workspace`).

   - only a root gets `skills`, `commands`, `setup` and `project`, the project's skills,
     commands, setup and settings, writes its tasks and its workspaces, and starts sessions for
     the user (`agent_launch` with `kind` `led` or `handed`) (`docs/tools.md`, "The project", "The
     workspace", "Sessions an agent starts"): a child does its brief and reads the workspaces.
     Every agent gets `tasks`, `run` and `run_status`, the names `commands_list`,
     `commands_run` and `commands_status` had until #131, and `forge`, `tickets` and
     `workspace` `remove`, the names `forge_read`, `forge_write`, `ticket_read` and
     `workspace_remove` had until #141; the old names are still served under the new ones for
     one release.

   With the project's repositories declaring a forge (`forge`) and a tracker (`tickets`), a root
   has 27 tools, a child that may have children (a lead) 21, a child at the depth limit (a leaf
   worker) 16; without a forge, one fewer each, and one fewer again without a tracker (25, 19
   and 14 with neither).

   **The budget.** Every tool loads upfront (rule 7), on purpose: Anthropic's line for tool search
   (§3: more than 10 tools or 10k tokens of definitions) is where search starts to help, not a
   limit, and Flottille's lists pass 10 tools, which is why each family is one tool with an
   `action` rather than one tool per verb. Two guards, in the size test
   (`the_biggest_list_stays_under_the_guards_on_tools_and_tokens`), say when the list grows too
   big to be read well:

   - at most **40 tools** in the biggest list of each role (a root, a child, a child at the depth
     limit, each with a forge and a tracker);
   - at most **20,000 tokens** of definitions in the biggest list, counted at 3 characters a
     token, the worst case of JSON schemas (4 usually): **60,000 characters**.

   They are not a number to trim to. Before #264 the test capped the characters (28,000, then
   29,000 with #198, 30,000 with #262), a figure that came from the tokens at 3 characters a
   token and that nobody had chosen as a size for the texts: from #198 on, every new tool
   (#224, #225, #233, #254, #259) paid for its place by shortening the descriptions and schemas
   of others, and agents lost examples and guidance. **A tool keeps the description and the
   example it needs; a new tool is never paid for by shortening another, and a review refuses
   such a trim.** A tool cannot be withheld by context (an agent may need to read or write a
   spec from anywhere), so when a guard fails, nobody trims: open a discussion with the
   maintainer. The ways out are a new concept as one family tool with actions (as `forge` and
   `tickets`), detailed guidance read on demand (as `skill_read`), or tool search for rarely
   used families.

   **Since #1292, the families an agent rarely calls are read on demand**: `services`, `setup`,
   `project`, `connections`, `vault`, `agent_launch` and `routine` (#1129) are listed with a short
   description that keeps what the family is, the rule not to miss and one example, and a schema
   that keeps every argument's name, type, enum and bound but not its sentence; their whole text
   (the full description, then each argument's sentence) is their guide, given with the agent's
   first call of the family or by `{"action": "guide"}` (`docs/tools.md`, "Guides read on
   demand"). Nothing is shortened: a tool's text moves to the moment it is needed. Since #1917,
   `forge` and `tickets` are read on demand too: each took a tenth of the list alone, mostly
   its arguments' sentences, and the guard now says so of any family past 6,000 characters. The
   families every session uses (`run`, the files, the tree's tools) stay whole. A
   repeated text says it once (`fs_list`, `fs_write` and `fs_edit` name `fs_read`'s
   `repository`, `session_read` `session_send`'s `project`). **Tool search is not a way out for
   the agent door**: Claude Code finds a deferred tool through its own `ToolSearch` tool and
   Codex through its own `tool_search`; bare mode gives the agent no tool but Flottille's
   (`tools: []` for Claude, `omit_tools_from: ["deferred", "code_mode"]` for Codex), and ACP has no
   notion of a deferred tool: deferring would hide the tools from an agent that cannot search
   for them.

   Measured with that test, the biggest list is a root's with a forge and a tracker:

   | | Tools | Characters |
   |---|---|---|
   | Before #141 (forge, ticket and removal tools apart, a 27,000 limit) | 25 | 26,889 |
   | After #141 (`forge`, `tickets`, `workspace` complete families) | 23 | 25,236 |
   | After #259 (`web`; no other tool shortened: the 29,000 limit of #198 raised to 30,000) | 27 | 29,660 |
   | After #264 (the texts cut from #224 on restored; the two guards) | 27 | 30,866 |
   | Before #1292 (30 tools; with `routine`, #1289, 62,480: over the guard) | 30 | 59,565 |
   | After #1292 (five families read on demand, repeats said once; `routine` counted whole) | 30 + 1 | 55,557 + 2,915 = 58,472 |
   | After #1292, round 3 (`workspace`'s `machine` argument, #1371, +190; `agent_launch` read on demand too; `vault`, with its `propose`, and `routine` whole counted) | 30 + 1 | 58,155 |
| After #1289, round 6 (`routine` in the list, listed short, read on demand; no longer counted a second time by an allowance; whole it is 58,399) | 31 | 57,291 |
   | After #1917 (`forge` and `tickets` listed short, read on demand; 59,872 before, with the `memory` tool of #1900) | 32 | 48,355 |

   By role before #1292: a root 59,565, a child 50,331, a child at the depth limit 41,958; after
   it 55,557, 47,668 and 39,295 (the size test's count: the definitions as listed, title and
   annotations included). By role after #264: a root 27 tools and 30,866 characters (about 10,300 tokens at 3 characters
   a token), a child 21 and 23,784, a child at the depth limit 16 and 17,821. The guards leave
   room for 13 more tools and about 29,000 more characters in the biggest list.

   **Every family is complete** (#141): what the window lets the user list, search, read,
   create or change, a family lets the agent do under the gate, or this table says why not.

   | Family | List | Search | Read | Create | Change | Left out, and why |
   |---|---|---|---|---|---|---|
   | `forge` | `list` (state, branch) | `list` by branch | `show` (a workspace's branch, or a number) | `create` | `comment`, `edit`, `merge`, `checks`, `close` (a `comment` first, `delete_branch`), `reopen` (#243) | Deleting a branch on its own: `close` deletes the pull request's, `workspace` `remove` the workspace's own. |
   | `tickets` | `list` (state, label, assignee), every ticket in one call | `search` | `show` | `create` (GitHub) | `comment`, `edit`, `close`, `reopen` (GitHub) | Every write on Jira: Flottille reads Jira and writes nothing to it, by the user's decision; Bitbucket's issues: no tracker of that kind is declared today. |
   | `workspace` | `list` | `list` (few, a line each) | `show` | `create` | `prepare`, `link_ticket` (null unlinks), `remove` | Renaming: a workspace's name is its branch and its folder, fixed when it is made, in the window as here. |
   | `skills` | `list` | `list` (few) | `show`, and `skill_read` for the text | `add` | `edit`, `remove` | Nothing. |
   | `commands` | `list` | `list` (few) | `show` | `add` (own words or a template) | `edit`, `remove` | Nothing. |
   | `tasks` | `list` | `list` (few) | `show` | `add` | `edit`, `remove` | Nothing. |
   | `setup` | `list` (each step whole) | `list` | `list` | `add` | `edit`, `remove`, `move` | A `show` of one step: `list` gives each whole. |
   | `project` | `machines` (the user's, #2106) | — | `settings`, `rules` | — | `set_settings`, `set_rules` | Listing, creating or removing projects: an agent works in its own project's places only, and another project is the user's to register. It reaches another registered project through a session there only (`agent_launch` with `project`, held for the user every time; `docs/tools.md`, "Sessions an agent starts"). |
   | `run`, `run_status` | — | — | `run_status` `output` | `run` | `run_status` `stop` | A list of the agent's runs: `run_status` with no `run` gives it (a root's tree's too), each run's id is also in the answer that started it and in the delivery that says it ended, and the window lists them for the user. |
   | `web` | — | `search` | `read` | — | — | Every write (a POST, a form): a GET already carries data out, and nothing an agent does needs to write to the web. |
   | `agent_*` | `agent_status` (every child) | — | `agent_status` (one, or `conversation`), `session_read` (another session of the project, a page) | `agent_launch` (a child in the caller's place, or a session for the user with `root`, in a workspace) | `agent_send`, `agent_stop`, `session_send` (a session the caller started, or the one that started it) | Changing a child's model or effort: `agent_send` with `model` or `effort`, between its turns; a child's provider is the one it was launched with, and only the user sets a mode. |

10. **The idempotency key** of a call is read from the call's `_meta` (`claudecode/toolUseId` for
    Claude). `claude` calls Flottille's server itself and sends it with every call; the bridge
    never sees MCP calls. Check that the `claude` version Flottille pins still sends it, and fall
    back to no deduplication, said once per agent in the daemon's log, when a call has none.

11. **The server explains Flottille to the agent.** The `initialize` result (and `server/discover`'s)
    carries the `instructions` of `crates/flottille/roles/guide.md`: under 400 words, well under
    the 4,096 characters Claude Code keeps, one text for every agent. Anthropic's guidance asks
    that a tool's description tell a new colleague what the tool is for; an agent that is told
    nothing of the system around its tools invents it (it claimed that tools "may appear during the
    session"). It says only what holds in the code, and a test checks that every tool it names
    exists.

### Pilot door

12. **The outside agent probably uses tool search**, so the pilot door's server instructions
    (under 4,096 characters) say what Flottille is and when to reach for its tools: start and
    follow agents, read their state and conversations, and catch up with events.
13. **Waiting without polling**: `events_since {after, wait_seconds?}` holds the call up to
    `wait_seconds` (at most 90, under Claude Code's 2-minute backgrounding) and returns as soon
    as an event arrives, with the next sequence number to ask for.

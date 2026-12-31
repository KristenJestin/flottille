# Reference: ACP, the adapters and Claude's stream-json mode, as of October 2026

Checked on 2026-10-23 from the published packages, crates and repositories. Re-check versions
when you start: these move every week.

## The protocol and the Rust crate

- ACP (Agent Client Protocol, github.com/agentclientprotocol/agent-client-protocol): JSON-RPC
  over stdio, one message per line. Stable wire protocol **v1** (release 1.12.0, schema 1.26.0);
  a draft v2 exists (alpha), do not build on it.
- v1 methods. Agent side: `initialize`, `authenticate`, `session/new`, `session/load`,
  `session/list`, `session/resume`, `session/close`, `session/delete`, `session/prompt`,
  `session/cancel`, `session/set_mode`, `session/set_config_option`, `logout`. Client side:
  `session/request_permission`, `session/update`, `fs/read_text_file`, `fs/write_text_file`,
  `terminal/*`, `elicitation/*`.
- Rust: the official crate **`agent-client-protocol`** (3.5.0, repository
  agentclientprotocol/rust-sdk), schema crate `agent-client-protocol-schema`. Client side:
  `AcpAgent::from_str("cmd args")` spawns the agent on stdio; handlers are registered on
  `Client.builder()` (`on_receive_notification` for `SessionNotification`, `on_receive_request`
  for `RequestPermissionRequest`); then `connect_with(agent, |conn| …)` sends `initialize`,
  `NewSessionRequest` (cwd, `mcpServers`, `_meta`) and `PromptRequest`. See
  `examples/yolo_one_shot_client.rs` in that repository.
- Flottille does **not** declare the `fs` or `terminal` client capabilities: agents have no
  built-in file or terminal tools in bare mode, everything goes through Flottille's MCP tools.
- Do not declare `clientCapabilities.subagents`: agents must not have native sub-agents at all.

## Adapters

| Agent | How | Version seen |
|---|---|---|
| Claude Code | **Flottille's own bridge**, `flottille bridge claude` (Rust, inside Flottille's binary), below. The official adapter `@agentclientprotocol/claude-agent-acp` (TypeScript, on the official Claude Agent SDK) is not used. | `claude` 2.1.295 (the adapter was 0.95.0, on Agent SDK 0.3.309) |
| Codex | **Flottille's own bridge**, `flottille bridge codex` (Rust, inside Flottille's binary), in front of `codex app-server` on stdio. The adapter `@agentclientprotocol/codex-acp` (TypeScript, drives `codex app-server`; `CODEX_PATH`, `CODEX_CONFIG`) is not used. | `codex` 0.162.0 and 0.162.1 (the adapter was 2.2.2; Hemera patched 1.12.0) |
| OpenCode | native `opencode acp` | 1.19.0; errors and retries seen on 2.7.0 too |
| Gemini CLI | native `gemini --acp` | 0.65.0 |

Claude Code itself (2.1.295) has no native ACP mode; Codex (0.162.0) neither. The Codex bridge
is described in `docs/agents.md` ("Bare mode for Codex", "The Codex bridge").

## Claude, through Flottille's own bridge

Claude Code has no ACP mode of its own. Flottille does not run the official adapter (it needs a
JavaScript runtime behind a Rust program); its bridge speaks ACP to the daemon and drives the
user's `claude` in the stream-json mode that the official Agent SDKs use. What the bridge sends
and reads was taken from the TypeScript Agent SDK 0.3.309 (the one the adapter 0.95.0 runs on) and
checked against `claude` 2.1.295; `flottille doctor` warns on another version. The mapping is in
`docs/agents.md` ("The Claude bridge").

- **Arguments**: `--output-format stream-json --verbose --input-format stream-json`, and, for bare
  mode, `--tools=` (no built-in tool), `--setting-sources=` (no user, project or local settings:
  Claude Code's default loads all three, with their hooks, plugins and skills), `--strict-mcp-config`
  with `--mcp-config <file>`, `--allowedTools=<exact names>`, `--permission-prompt-tool=stdio`
  (Claude's permission prompts come to the bridge as control requests),
  `--include-partial-messages` (text and thinking as stream deltas), `--thinking-display=summarized`
  (a hidden option: without it, this mode leaves the API's default, which sends the thoughts of
  recent models as a signature with no text), and `--session-id=<uuid>` or `--resume=<id>`. The SDK writes a flag with a value as `--flag=value`.
- **Control requests** on stdin and stdout (`{"type": "control_request", "request_id", "request":
  {"subtype", …}}`, answered by `{"type": "control_response", "response": {"subtype": "success" |
  "error", "request_id", "response" | "error"}}`), both ways. The bridge sends `initialize` (with
  `systemPrompt`, a list of texts, and `systemPromptSnapshot`: this is the only way to keep the
  cache boundary), `interrupt` and `set_model`; `claude` sends `can_use_tool` (`tool_name`,
  `input`, `tool_use_id`), answered `{"behavior": "allow", "updatedInput"}` or `{"behavior":
  "deny", "message"}`.
- **Messages** from `claude`: `system` (`init`, `status`, `compact_boundary` with
  `compact_metadata.post_tokens`, `api_retry`), `stream_event` (Anthropic stream events),
  `assistant` and `user` (whole messages, with `tool_use` and `tool_result` blocks), `result` (the
  end of a turn: `subtype`, `is_error`, `stop_reason`, `usage`, `modelUsage` with each model's
  `contextWindow`, `total_cost_usd`). A prompt is a `user` message written to stdin.
- **The Rust crate `claude-agent-sdk-rs`** (0.6.4, unofficial, MIT) was considered and not taken:
  it cannot send the system prompt with its cache boundary (its `initialize` carries hooks only),
  has no load with history, puts the MCP configuration with the token on the command line, pipes
  `claude`'s stderr without reading it unless given a callback, and brings a dozen dependencies.
  The crate named `claude-agent-sdk` names an Anthropic repository that does not exist; it is not
  official either.

## What a turn used

The daemon records what each turn used, one row per turn and model, in the store's table
`turn_usage`: the agent (its id, its title), its session (the root's id), its project and
workspace by name, the kind of agent (`provider`), its role, the model, the start and the end of
the turn (milliseconds), its stop reason, the tokens (`input`, `output`, `cache_read`,
`cache_write`, `reasoning`), the cost in USD and `tuning`, the optimisations on during the turn
(`docs/usage.md`), the effort the agent ran with (empty when it had none), what the turn was for
(`purpose`) and, for a review's agent, the review's pilot (`docs/usage.md`, "What a turn was for"),
and what filled the agent's context at the end of the turn (`filled_instructions`,
`filled_files`, `filled_tools`, `filled_replies`, `filled_compaction`, `filled_memory`, in
estimated tokens;
`docs/usage.md`, "Where the tokens go"), `NULL` in a row of the judge or the compactor, and the bot
the turn was for (`bot`, its id, empty for none, `NULL` when not known, and `bot_name`;
`docs/usage.md`, "The bot").
The Auto judge's and the compactor's one turn is recorded too, from the same answer, in the session
it worked for. A count the agent did not give is `NULL`, never 0. The rows are history: they
hold no reference to the agents or the workspaces, and stay when those go. The statistics read
them (`usage.stats`, `docs/usage.md`).

It comes with the end of the turn, the answer to `session/prompt`, in one of two shapes:

- **`_meta.flottille.usage`**, Flottille's own, which its bridges send: a list with one entry per
  model the turn used, each with ACP's names for the counts and `usage_update`'s for the cost,
  a key left out when it is not known:

  ```json
  {"stopReason": "end_turn", "_meta": {"flottille": {"usage": [
    {"model": "claude-fable-5", "inputTokens": 100, "outputTokens": 20,
     "cachedReadTokens": 1000, "cachedWriteTokens": 50, "thoughtTokens": 12,
     "cost": {"amount": 0.0125, "currency": "USD"}}
  ]}}}
  ```

- **ACP's `usage`** on the answer (unstable in v1, the crate's feature
  `unstable_end_turn_token_usage`): `inputTokens`, `outputTokens`, `thoughtTokens`,
  `cachedReadTokens`, `cachedWriteTokens`. OpenCode sends it (2.2.5, its optional counts only
  when they are not 0), with no model and no cost. It is read when `_meta.flottille.usage` is not
  there.

An answer with neither is one row without counts. A row whose model the agent did not name takes
the model the agent had taken. A cancelled turn records what its answer says it used.

What each bridge gives:

- **Claude**: the `result` that ends the turn has `usage`, the turn's counts of the main loop alone,
  and `modelUsage` and `total_cost_usd`, which in this stream-json mode are the session's running
  totals, across turns: a resumed session continues from the totals its transcript saved (the
  schema's descriptions in `claude` 2.1.x). The bridge keeps the last totals of each session
  (beside its history, gone with it) and says what each model's totals grew by since: one entry
  per model that grew, each with its own cost; the turn's `usage` is not split, as `modelUsage`
  is already per model. A total that went down was reset (`/clear`): its whole value is the
  turn's. A session the bridge kept no totals of, and a result without `modelUsage`, give one
  entry from `usage`, without cost, its model named when the session used only one, else the model
  the main loop's last message was answered by (`message.model`): the id an alias resolved to,
  never the alias.
- **Codex**: what `thread/tokenUsage/updated`'s `total` grew by over the turn (`last` is the last
  request alone, not the turn), with the turn's model: `inputTokens` without the
  `cachedInputTokens` it counts, which are `cachedReadTokens`; `reasoningOutputTokens` as
  `thoughtTokens` (counted in the output too, as Codex does); `cacheWriteInputTokens` when Codex
  gives it. No cost.

## Codex

`codex features list` shows `multi_agent` stable and **on by default**, plus `unified_exec`
(background terminals) and `shell_tool`. Bare mode turns them off through `CODEX_CONFIG`
(nested objects, never dotted keys) and needs the adapter patch described in `hemera.md` §2.

## OpenCode

What `opencode acp` says while its model's provider refuses it, read in its source at the tag
`v1.19.0` (under `packages/`), and in the log of a real session at a free model's limit:

- **A request tried again: nothing over ACP.** OpenCode sends a refused request again by itself
  (`opencode/src/session/retry.ts`): 5 times at most, 2 s then twice as long each time, or after the
  provider's `retry-after`, however long, in one silent wait. Its ACP agent reads the
  `session.status` that says so for `idle` only (`opencode/src/acp/event.ts`).
- **Its own server says it.** `opencode acp` always runs OpenCode's HTTP server on 127.0.0.1
  (`opencode/src/cli/cmd/acp.ts`), the one its ACP agent is itself a client of. `--port=<n>` gives it
  a port, else it takes 4096 or any free one and says it nowhere. A port given that is taken ends
  the process. `GET /global/event`, with HTTP Basic's `opencode:<OPENCODE_SERVER_PASSWORD>`, is a
  stream of events, one JSON object per `data:` line:

  ```json
  {"directory": "/work/app", "payload": {"type": "session.status", "properties": {
    "sessionID": "ses_…", "status": {"type": "retry", "attempt": 1,
      "message": "Free usage exceeded, subscribe to Go", "next": 1798646000000,
      "action": {"reason": "free_tier_limit", "provider": "opencode", "title": "Free limit reached",
        "message": "…", "label": "subscribe", "link": "https://opencode.ai/go"}}}}}
  ```

  `next` is when it tries again, in ms. `action` is there for the limits of OpenCode's own models
  alone: `free_tier_limit`, and `account_rate_limit` for its paid plan, whose `message` says which
  limit and when it resets, and whose `link` names the user's workspace. `busy` follows when the
  request is sent again. Nothing says it twice: who was not listening does not hear it.
- **A request given up on** ends the prompt with an ACP error, `-32603`, message `Internal error:
  <the provider's words>`, `data` `{"service": "session", "errorName": "APIError"}`
  (`opencode/src/acp/service.ts`, `promptResponse`); `UnknownError` for one that is no HTTP answer,
  `ContextOverflowError` for a conversation too long. A sign-in missing is `-32000`. The HTTP status
  is in the server's `session.error` only (`error.data.statusCode`), said before the prompt's answer.
- **A cancel** (`session/cancel`) ends the wait of a retry at once: the prompt is answered
  `cancelled`.

2.7.0 says it otherwise (seen on the published program, its model on loopback):

- `opencode acp` takes no `--port`: it prints its help and ends with 1. Its server is a process of its
  own (`opencode serve --stdio`), in a process group of its own, that ends when its agent does.
- **A request tried again** is said over ACP, a `session_info_update` with
  `_meta["opencode/retry"]`: `{"attempt": 2, "nextRetryAt": "2026-…Z", "error": {"type":
  "provider.rate-limit", "message": "…", "status": 429, "retryAfterMs": 7200000}}`.
- **A request given up on** ends the prompt with an error whose `data` is `{"service": "session",
  "errorName": "provider.quota", "status": 402, "retryAfterMs": 7200000}`: `-32003` for a quota,
  `-32603` for the rest, `-32000` for a sign-in. `errorName` is one of `provider.*`.
- **A session it does not have** refuses `session/resume` and `session/load` with `-32602` and `data`
  `{"sessionId"}`, as one made in another folder does. 1.19.6 answers `-32603`, `data` `{"service":
  "session"}`, and opens in the folder it was made in a session given another one.

## Use of a subscription

The Claude Agent SDK documentation says third-party developers may not offer claude.ai login or
its rate limits in their products without approval. Flottille provides no login: it runs the
user's own `claude`, signed in by the user, for that user. Never describe Flottille as a product
that uses its users' subscriptions.

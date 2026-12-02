# Harness integrations

## Capability matrix

Evidence checked December 2, 2026. Cairn was inspected in the adjacent local repository's Rust host (`crates/host/src/presentation/http.rs`, `view.rs`, and `application/session.rs`) and browser client (`packages/terminal/src/mobile.ts`). Protocol fixtures test the mapping. A live GET from this environment could not reach the local host, so live operation is not yet demonstrated.

| Capability | Cairn adapter | Codex adapter | Claude Code adapter |
| --- | --- | --- | --- |
| Identity | `threadId`, separate from host chat ID used for reopening | `thread-id` | `session_id`, with `prompt_id` for turns |
| Discovery | Authenticated list of currently open host chats | Explicit completion hook only | Explicit lifecycle hooks |
| Working | `busy`; a newer `turn` lifecycle marker can establish a fresh start | Unsupported by completion hook | UserPromptSubmit |
| Needs input | Pending question ID; prompt and review are discarded | Unsupported by completion hook | Not tracked |
| Review | Explicit `outcome: completed` | `agent-turn-complete` | Stop |
| Interrupted | Explicit interrupted/failed outcome | Unsupported by completion hook | StopFailure; user interrupts untracked |
| Unknown | Failed/recovered snapshots, disappeared chats or host failure | On Cove startup; current execution cannot be reconciled | SessionStart, SessionEnd and Cove startup |
| Reconciliation | Current snapshots restore execution without repeating attention | None | Session callbacks only; no live health check |
| Return | Loopback browser URL with host chat ID fragment | Copy `codex resume <thread-id>` | Copy `claude --resume <session-id>` |
| Live evidence | Local source inspection and fixture tests; live connection blocked here | Official contract and CLI fixture; real delivery unverified | CLI 2.1.334 inspected; fixtures and CLI workflow tested; real delivery unverified |

Codex was selected as the second harness because it is already used in this development environment. The adapter follows the [official notification contract](https://developers.openai.com/codex/config-advanced/#notifications), not private session-database scanning. Its successful-completion event includes thread and turn identities, but does not establish other execution states. The [configuration reference](https://developers.openai.com/codex/config-reference/) specifies user-level `notify` setup; project-local configuration cannot override it.

Claude Code now has a main-session hook adapter. See [Claude Code setup, preserved hooks and limitations](claude-code.md).

## Cairn setup and bounds

Select the existing Cairn library directory in HARNESSES. For a `cairn` shell function, this is the directory passed to `--root`, not the current project passed to `--cwd`. The conventional `~/code/cairn` location is prefilled when `.cairn/host-token` exists; it is only a suggestion until Connect is selected. Cove does not execute or parse shell functions. The adapter reads `.cairn/host-token`, requiring a private regular file owned by the current user, with a valid 43-character token. A symlink token file is rejected. The token is not logged or persisted in Cove. The host must already be running. Cove never starts or restarts it.

Requests go only to `http://127.0.0.1:<configured-port>`. Proxies and redirects are disabled, the bearer token stays local, and each request has a two-second timeout. Calls are read-only:

- `GET /api/terminal` for host process identity.
- `GET /api/chats` for currently open chats.
- `GET /api/workspaces` for project labels.
- `GET /api/chats/<validated-id>` for current lifecycle state.

Responses are bounded to 3 MB, chat discovery to 128 entries, and detailed snapshots to 2,000 events. The last endpoint also contains event text and question previews in Cairn's current protocol. Cove transiently receives that bounded response, deserializes only lifecycle IDs/kinds and state fields, then discards the response. It neither requests saved history nor stores transcripts. A dedicated metadata endpoint in Cairn would remove this transport overhead, but no Cairn changes are included here.

The worker repeats approximately three seconds after a refresh completes. It polls, rather than holding one SSE connection per conversation, to avoid consuming Cairn's limited stream slots. Short intermediate states can be missed. A retained newer turn marker can still establish a turn that both started and ended between polls. An unavailable chat or host makes execution unknown; it does not mean success.

Reopening uses `http://127.0.0.1:<port>/#<host-chat-id>`. Browser pairing belongs to Cairn; tokens are never put into return URLs. Cove's default browser-opening call uses macOS's URL handler.

## Existing Codex notification handlers

The setup screen parses the user TOML configuration at `$CODEX_HOME/config.toml`, or `~/.codex/config.toml` by default, bounded to 256 KB. A command invoking `cove codex-notify` is reported as configured; no second `notify` entry is needed. A different handler is preserved in the suggested combined command:

```toml
notify = ["/Applications/Cove.app/Contents/MacOS/cove", "codex-notify", "--forward", "/absolute/path/to/existing-handler", "existing-argument"]
```

Replace the existing top-level entry with the generated combined entry and restart Codex. Cove never changes Codex's configuration. Recheck config rereads it. Detection establishes configuration, not that a live notification has been delivered. Copied configuration uses the installed app when present, otherwise the running executable.

Codex appends its JSON payload to this argument vector. Cove ingests it locally and passes the original payload, unchanged, to the explicitly configured existing program. Forwarding still runs when local ingestion fails. The handler is launched directly without a shell; only trusted CLI arguments select its program and fixed arguments. Event metadata cannot select commands. Cove rejects forwarding back into its own notification handler. Payloads over 256 KB are rejected before either path runs. No credentials or handler arguments are saved in Cove's settings or ticket database.

## Conservative recovery

Replayed snapshots have deterministic event identities. Current execution is reconciled independently of event deduplication, so recovery from a connection failure can restore Running or Idle without changing the saved column or repeating dismissed notifications.

A Done ticket reopens only after an authoritative newer start. Cairn compares turn markers while observing the same host process. If Cove missed the baseline, the host restarted, or the marker was truncated from Cairn's replay buffer, current busy state alone cannot reopen Done. Inspection or a subsequent observed start is required. Pending input remains visible until a snapshot explicitly establishes it was resolved, or a fresh turn supersedes it.

The adapter's observation baseline is in memory; the board, manual decisions, ordering watermarks and recent event identities are durable. The Codex hook has no source timestamp or sequence, so unseen completion-only results are ordered by receipt. They can update Review, but cannot reopen Done. It cannot provide a full lifecycle model or reliably order arbitrarily delayed old completions. Producers needing that guarantee must supply source ordering through the normalized event contract.

Recent replay deduplication retains 10,000 identities across integrations. Older normalized events remain protected by per-ticket source ordering. An ancient Codex notification replayed beyond that retention boundary has no independent source ordering and can be treated as a fresh receipt, except that it still cannot reopen Done.

## Validation still required

Before treating the feasibility slice as complete, run a real Cairn turn and a real Codex turn, inspect their resulting tickets, use both return paths, restart Cove, and replay the same event. Verify native notifications on the actual displays. No live agent execution, provider access, global hook installation or change to Cairn was performed during implementation.

Related code: `src/infrastructure/cairn.rs`, `src/infrastructure/codex.rs`, `src/main.rs`.

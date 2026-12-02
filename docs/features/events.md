# Event contract and ticket rules

## Boundary and storage

`cove event` reads one JSON object from standard input, with an 8 KB limit. `cove codex-notify <json>` accepts the documented Codex completion payload, bounded to 256 KB, discards message text and maps it into the same workflow. Neither command needs the GUI to be running. The CLI and GUI must use the same `COVE_DATA_DIR` if it is overridden.

`cove claude-hook` receives up to 256 KB of Claude Code lifecycle JSON on stdin. The adapter uses stable main-session and prompt identities, maps supported callbacks, discards private text fields and emits no stdout. See [Claude Code hooks](claude-code.md) for mappings and setup.

`cove codex-notify --forward PROGRAM [ARGS...] <json>` additionally invokes the existing user-configured notification handler with that same payload as its final argument. It uses a direct argument vector, never shell interpolation, and attempts forwarding even when ingestion fails. Executable selection comes solely from the trusted CLI/configuration, never from event fields. Forwarding into `cove codex-notify` is rejected to prevent recursion. The same 256 KB payload limit applies before forwarding. See [setup and preservation of existing handlers](integrations.md#existing-codex-notification-handlers).

No inbound network listener or unauthenticated MCP server is exposed. Same-user processes write through Cove's CLI into a private SQLite database. This is a local user boundary, not a defense against malicious code already running as that user.

The domain owns ticket state and conservative transitions. The application validates ingestion and defines the storage port. Infrastructure implements SQLite transactions, filesystem protections and harness adapters. Presentation owns the CLI, board and native panel. There is one bounded context and one crate; no workflow engine or provider runtime is embedded.

SQLite commits the processed identity and updated ticket together using an immediate transaction. Duplicates cannot leave a half-updated ticket. Tickets use `(integration, conversation_id)` identity; local numbers are presentation identifiers. The store uses full synchronous writes, a three-second busy timeout and a rollback journal. A process failure before commit leaves the previous durable state intact.

## Normalized event

```json
{
  "integration": "cairn",
  "conversation_id": "stable-thread-123",
  "event_id": "source-event-456",
  "turn_id": "source-turn-789",
  "kind": "started",
  "occurred_at": 1796202000000,
  "sequence": 42,
  "title": "Build the settings screen",
  "project": "cove",
  "reason": "",
  "origin_id": "host-chat-123"
}
```

`occurred_at` is Unix time in milliseconds; producers must replace the example timestamp with their actual event time. Fields and kinds are strict. `sequence` and `origin_id` may be null or omitted. Other fields are required.

| Field | Contract |
| --- | --- |
| `integration` | `cairn`, `codex` or `claude_code` |
| `conversation_id` | Stable harness identity, never a project path or title |
| `event_id` | Stable unique source event identity within the integration |
| `turn_id` | Stable source turn identity, retained across its lifecycle events |
| `kind` | `started`, `observed_working`, `needs_input`, `input_resolved`, `completed`, `interrupted`, `disconnected` |
| `occurred_at` | Positive integer; at most 60 seconds ahead of ingestion time |
| `sequence` | Optional monotonically increasing integer across the entire conversation, not reset per turn |
| `title` | Nonempty, at most 160 UTF-8 bytes, no control characters |
| `project` | At most 160 UTF-8 bytes, no control characters |
| `reason` | At most 240 UTF-8 bytes, no control characters; suitable for on-screen display |
| `origin_id` | Optional host chat identifier for a Cairn return link; never a URL or command |

Identifiers contain 1–200 ASCII letters, digits, dots, colons, underscores or hyphens. Numeric ordering values must fit SQLite's signed 64-bit range. Events cannot provide URLs, shell commands or executable action payloads. The application constructs return links and resume commands from known harnesses and validated identifiers.

Use source sequence consistently where the harness provides one. When both current and incoming events have a sequence, it wins over timestamps; otherwise timestamps order events, with equal or older timestamps ignored. Mixing ordered and unordered producers for one conversation is unsupported because it can weaken the watermark. Different turns' terminal events cannot overwrite a currently tracked newer turn. Codex's completion-only adapter allows a newer receipt to update an idle Review ticket, with the limitations in the capability matrix.

## Transitions

| Evidence or user action | Column | Execution / notification |
| --- | --- | --- |
| Fresh `started` | Working, including from Done | Running; clears previous input and attention |
| `observed_working` | Working unless input is pending; cannot reopen Done | Running |
| `needs_input` | Needs you | Idle; requests attention |
| `input_resolved` | Working | Running; clears input and its attention |
| `completed` | Review unless input remains pending | Idle; requests attention for the result |
| `interrupted` | Paused unless input remains pending | Interrupted |
| `disconnected` or Cove startup | Retain last meaningful column | Unknown |
| User Done | Done | Retain observed execution; dismiss attention |
| User Pause | Paused unless input is pending | Does not stop the harness |
| User Later | Retain column | Dismiss attention only |

Only a fresh `started` can reopen Done. Replay and rejected stale events do not request attention. Connection reconciliation updates execution without changing the column, input or notification state. Unknown initial evidence creates a Paused ticket with unknown execution. Completion never means the overall task is accepted.

Tests cover transitions, ordering, cross-harness identity, SQLite restart, replay, reconnection, command/URL rejection, private file boundaries and independent CLI processes. Run the commands in the repository README. The framework-free policy lives in `src/domain/ticket.rs`; the ingestion boundary and port live in `src/application/board.rs`.

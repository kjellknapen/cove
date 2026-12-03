# Security changelog


## 2026-12-03 — Vale local menu bridge

- Type: Config
- Severity: Low
- What changed: Added a same-user private Unix socket adapter for the existing native menu. Requests are bounded, checked against current process sessions and enabled menu IDs, and dispatched through existing UI handlers. The original icon returns after Vale's five-second claim expires.
- Why: Consolidate controls without transferring service ownership or bypassing existing validation/recovery. No TCP listener, transcript access, credential copy, or automatic service restart is added.
- Affected files: The native menu bridge and menu presentation adapters.
- Action required: Rebuild/reopen the desktop app or Cairn status helper; no data migration.
- Reference: The feature documentation's Vale menu integration section.

## 2026-12-02 — Add bounded observational Claude Code hooks

- **Type:** Hardening
- **Severity:** Low
- **What changed:** Added a 256 KB stdin lifecycle adapter, validated session/prompt identities, SHA-256 event identities based only on lifecycle identity, subagent exclusion and explicit session-state reconciliation. Prompts, results and transcript contents are not stored or read from files. The callback emits no context or permission decision and never exits with the blocking code 2.
- **Why:** Hook payloads must remain untrusted metadata. Replays and private message changes must not reopen Done, expose transcript contents or turn return actions into executable commands.
- **Configuration:** Reads the default user settings with a 256 KB bound. Suggested synchronous handlers preserve existing user hooks and use executable argument arrays with `onFailure: continue`; Cove does not write settings, change disabled-hook policy or copy unrelated settings. Tickets offer a validated copy-only resume command.
- **Affected files:** `src/infrastructure/claude.rs`, `src/infrastructure/claude_setup.rs`, `src/domain/ticket.rs`, `src/main.rs`, `src/presentation/desktop.rs`, `src/presentation/macos.rs`, `tests/cli.rs`.
- **Action required:** Install the updated app, merge the copied hooks object into user settings while retaining other keys, then restart Claude Code. Modern prompt-ID and exec-form hook support is required.
- **Reference:** [Claude Code hooks](../features/claude-code.md), [event contract](../features/events.md).

## 2026-12-02 — Preserve existing Codex notification handlers explicitly

- **Type:** Hardening
- **Severity:** Low
- **What changed:** Added bounded read-only TOML configuration detection and an explicit `codex-notify --forward PROGRAM [ARGS...]` mode. Existing Cove hooks are recognized instead of duplicated. Other handlers remain in the suggested combined argument vector, and are invoked even when Cove cannot ingest an event.
- **Why:** Replacing `notify` must not silently disable the user's existing notification integration. Forwarding uses a direct process argument vector; event data is passed only as the final opaque payload and cannot select a program. Self-forwarding is rejected. Parse errors do not echo configuration contents.
- **Affected files:** `src/infrastructure/codex_setup.rs`, `src/infrastructure/codex.rs`, `src/main.rs`, `src/presentation/desktop.rs`, `tests/cli.rs`.
- **Action required:** None for an existing Cove hook. When another handler is configured, explicitly replace that one entry with the combined line shown by Cove and restart Codex. Cove does not edit it automatically.
- **Reference:** [Existing notification handlers](../features/integrations.md#existing-codex-notification-handlers), [event contract](../features/events.md).

## 2026-12-02 — Establish private local ingestion and safe return actions

- **Type:** Hardening
- **Severity:** Medium
- **What changed:** Added bounded, strict normalized event validation; safe identifiers instead of arbitrary action URLs or commands; private owned regular state files; symlink and shared-permission rejection; one desktop writer lock; transactional ticket/event updates; bounded replay metadata; and explicit local removal with SQLite secure deletion and compaction.
- **Why:** Agent metadata is untrusted display input. Hook ingestion must not turn it into executable commands, arbitrary URL launches or publicly readable local state.
- **Integration access:** Cairn requests use an existing private bearer token, numeric loopback only, GET only, no proxy, no redirect and bounded responses with timeouts. Cove exposes no network listener, does not persist the token and does not import provider credentials or saved transcripts. Current detailed Cairn responses transiently contain event data; only state metadata is deserialized for tickets.
- **Affected files:** `src/domain/ticket.rs`, `src/application/board.rs`, `src/infrastructure/`, `src/main.rs`, `src/presentation/desktop.rs`, `src/presentation/macos.rs`.
- **Action required:** Use a private data directory; configure the existing Cairn library explicitly; install the Codex completion hook explicitly if desired. Keep harness approvals in their originating interface. Do not mix source-ordering contracts for one conversation.
- **Reference:** [Event contract](../features/events.md), [adapter limitations](../features/integrations.md), [desktop privacy](../features/desktop.md).

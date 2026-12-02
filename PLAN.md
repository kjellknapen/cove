# Cove

Cove is a local desktop companion that keeps agent conversations visible across harnesses. It provides a ticket board and actionable notifications near the macOS notch. Chat remains in Cairn or the originating harness.

Status: initial proposal, December 2, 2026. The name is selected; availability has not been checked. This document records the proposed implementation, not a commitment to a specific desktop framework or an expansion of Cairn's current roadmap.

## Problem and outcome

Running several agent conversations makes it difficult to distinguish ongoing work, conversations awaiting input, and work ready for review. Ordinary notifications are easy to miss and do not provide a durable overview.

Cove should answer three questions at a glance:

- What is working?
- What needs my attention?
- What have I reviewed and finished?

A successful first version lets the user leave multiple conversations running, return to a reliable board, and open the correct conversation directly from a ticket or notification.

## Product boundaries

Cove owns tickets, board state, attention notifications, and links back to conversations. Harnesses own execution, tools, approvals, authentication, and transcripts. Cairn remains a separate product and supplies events for its own sessions.

Cove does not initially provide chat, execute agents, approve commands, copy complete transcripts, manage provider credentials, synchronize across devices, or offer team accounts. Existing agents must remain usable when Cove is closed.

Start with macOS. Support machines without a notch through an equivalent top-of-screen presentation. The board remains accessible from a menu bar item even when the notification surface is hidden.

## Ticket behavior

A tracked conversation creates one ticket. Reopening or resuming that conversation updates the existing ticket. Use the integration identity plus a stable harness conversation identifier; project paths and titles are metadata, not identity.

Proposed columns:

| Column | Meaning |
| --- | --- |
| Working | The harness is actively working on the next response. |
| Needs you | A question, approval, or blocking condition needs attention. |
| Review | The agent finished a response and its result is ready to inspect. |
| Paused | Work is intentionally stopped or interrupted without a pending review result. |
| Done | The user explicitly accepted the work as finished. |

Execution status is separate from the column: running, idle, interrupted, or unknown. A connection loss sets execution status to unknown and retains the last meaningful column. It never implies completion.

Automatic transitions must be conservative:

- Starting a new turn moves the ticket to Working, including when reopening Done.
- An explicit input or approval request moves it to Needs you.
- A successful completed turn moves it to Review unless a stronger pending input request remains.
- A confirmed cancellation or interruption moves it to Paused, retaining the reason and any available result link.
- Only the user moves a ticket to Done.
- Ending a turn alone does not establish that the overall task is complete.

The first integration spike must verify which harness signals distinguish questions, approvals, cancellation, and successful completion. Missing signals remain explicit limitations; do not infer completion from inactivity or process exit alone.

## Board

Show the title, project, harness, current state, last meaningful activity, and a short reason when attention is needed. Opening a ticket returns to its originating conversation. If direct reopening is unsupported, show a clear fallback such as the session identifier and a copyable resume command.

Keep the first board simple: the five fixed columns, manual Done and Paused actions, and filtering by project or harness. Defer custom workflows, subtasks, dependencies, and automatic task decomposition.

## Notifications

Show an actionable notification near the notch when a conversation needs input or becomes ready for review. Include the harness, ticket title, and the reason for the notification. Open returns to the conversation; Later dismisses the notification while retaining the ticket's state.

Group nearby completions to prevent overlapping banners. Input and approval requests have higher priority than routine completion notices. Deduplicate replayed events so reconnecting does not repeat old notifications. Do not steal keyboard focus. Respect reduced motion and provide keyboard-accessible board actions.

Verify notch placement, full-screen and multi-monitor behavior, screen changes, and interaction with macOS notification preferences on real hardware before claiming support. Hide sensitive message excerpts by default; titles and short status reasons are sufficient for the first version.

## Integration model

Use lifecycle events from harness adapters as the primary source for observable execution state. Optional MCP tool calls add semantic details such as a blocker or review summary. Agent cooperation is useful but cannot be the only mechanism: a crash or omitted tool call must not leave the board silently reporting reliable activity.

Cove should expose its own integration surface. Do not add general ticket management to Cairn's retrieval MCP merely because Cairn is the first adapter.

The first adapter is Cairn. Select one additional harness actually used day to day during the feasibility spike. This validates that the model works across products before adding more adapters.

Use a small normalized event envelope: integration identity, conversation identity, unique event identity, event kind, source ordering where available, timestamp, and bounded metadata. Preserve source-specific uncertainties rather than manufacturing equivalent capabilities across harnesses. Validate identifiers, sizes, and permitted links at the integration boundary.

Duplicate or stale events must not reopen Done tickets or overwrite a newer turn. On reconnection, reconcile current harness state where supported. Otherwise show unknown status until fresh evidence arrives. Never discover conversations by indiscriminately importing private transcripts.

## Technical direction

Build a local macOS desktop application with durable local storage and a small adapter boundary. Prefer a native presentation for the notch and menu bar if the feasibility spike confirms it is practical. Select the framework after verifying lifecycle integration and window behavior; do not choose a stack solely to match Cairn.

Keep ticket transition rules in domain code, event ingestion and reconciliation in application workflows, and storage, harness connections, MCP transport, and desktop rendering in adapters. Avoid a generic workflow engine or plugin marketplace.

Use a transactional local store for tickets and processed event identities. Persist board state across restarts. Bound retained event metadata and make data removal explicit. A broken or unavailable adapter must not block other integrations or lose existing tickets.

Keep integration access local and authenticated where a transport crosses process boundaries. Do not expose an unauthenticated network listener. Opening a conversation must validate its target and must not execute arbitrary commands supplied by event payloads. Treat titles, summaries, paths, and tool-provided metadata as untrusted display data.

## Implementation slices

### 1. Prove the two boundaries

Inspect Cairn's existing host/session events and the chosen second harness's supported hooks or APIs. Record stable identifiers, available events, replay/reconciliation behavior, and resume mechanisms. Prototype a small notch-adjacent window on the target Mac, with a non-notch fallback.

Deliverable: a capability matrix, selected desktop stack, and a demo showing a real event from each harness plus an actionable top-of-screen notification. Do not claim automatic detection for unsupported events.

### 2. One complete Cairn workflow

Create a ticket from a Cairn conversation, display Working, move it to Review on successful turn completion, notify the user, and reopen the conversation. Persist tickets and support manual Done. Verify process restart and duplicate-event replay.

Deliverable: a usable single-integration vertical slice with documented setup and a focused transition/persistence test.

### 3. Prove cross-harness operation

Add the second adapter using the same ticket rules. Keep conversation identities separate across harnesses. Exercise simultaneous sessions and verify that failures in one adapter do not affect the other.

Deliverable: one board showing real conversations from both harnesses, with working return links or documented resume fallbacks.

### 4. Handle attention and recovery

Add supported approval/question signals, Paused, interrupted and unknown execution status, reconnection reconciliation, stale-event protection, and reopening completed work on a genuinely new turn. Surface unsupported signals clearly.

Deliverable: reliable behavior through agent cancellation, Cove restart, harness disconnect, and resumed conversations. Test transitions and trust boundaries rather than mirroring rendering details.

### 5. Finish desktop behavior

Add notification grouping, Later, keyboard interaction, reduced motion, screen-change handling, and project/harness filters. Verify title privacy and local data removal. Package the application and document installation, integration setup, limitations, and recovery.

Deliverable: an installable local app tested on the user's actual display setup, with no chat implementation or provider credential handling.

## Acceptance checks

- Two simultaneous conversations in different harnesses remain distinct and open the correct origin.
- Successful turn completion produces Review, never automatic Done.
- An input request remains visible until resolved or superseded by authoritative newer state.
- Duplicate and out-of-order events do not corrupt ticket state or repeat notifications.
- Disconnect and crash do not masquerade as successful completion.
- Restart preserves tickets and manual completion decisions.
- A new turn in a completed conversation reopens the existing ticket.
- Cove can be stopped without stopping the harnesses.
- Notifications work without taking focus and the board remains usable without a notch.
- Untrusted event metadata cannot execute commands or open arbitrary targets.

## Decisions still to validate

- Which second harness to support first.
- Which real lifecycle and deep-link capabilities each initial harness exposes.
- Whether one ticket per conversation remains sufficient in everyday use.
- Native desktop stack and distribution method, after the window prototype.
- Whether optional semantic MCP calls add enough value to ship in the first release.

Next step: run slice 1 before implementing the full board or expanding Cairn's MCP surface.

## Implementation checkpoint — December 2, 2026

An initial Rust application now exists alongside this proposal. It includes a five-column egui board, a native nonactivating AppKit attention panel, menu bar access, transactional SQLite state, a read-only Cairn snapshot adapter and a Codex completion-hook adapter. The supplied designs guide presentation; the proposal's conservative ticket rules and prohibition on inline approvals guide behavior.

The [current documentation](docs/README.md) records the implementation, setup, capability matrix and limitations. Domain, adapter-fixture, storage and CLI tests verify behavior without agents or accounts. No changes were made to Cairn or global harness configuration.

The feasibility deliverable is **not yet fully validated**: real event delivery from both harnesses, correct return paths and interactive notch/display behavior still require a hardware pass. The development environment could not reach the running Cairn host or complete packaged-app UI inspection. The existence of a board and app bundle does not establish those acceptance checks. Codex's selected completion hook cannot provide a complete lifecycle model. The initial local bundle is ad hoc signed, without notarization.

A subsequent Claude Code adapter adds explicit main-session prompt, response, API-failure and session lifecycle hooks, with setup that preserves existing user hooks. Its [current behavior and limits](docs/features/claude-code.md) are verified through fixtures and CLI processes; real hook delivery remains a separate acceptance check.

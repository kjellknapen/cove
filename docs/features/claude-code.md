# Claude Code hooks

## Setup

Install the current Cove bundle with `task install`, then reopen it. Under HARNESSES, choose CLAUDE CODE and COPY HOOKS CONFIG. Merge the copied `hooks` object into `~/.claude/settings.json`, retaining the file's other settings. Existing user hook entries are included, including Stop handlers. Recopy after any intervening settings edits to avoid replacing newer hook changes. Restart Claude Code and use RECHECK CLAUDE CONFIG in Cove.

The setup screen reads at most 256 KB from the default user settings file. It never writes Claude configuration, copies unrelated settings or changes `disableAllHooks`. It recognizes Cove's synchronous, unfiltered command handlers for all five registered events and reports disabled hooks. Project, managed, session and custom-directory settings are outside this user-file check; detection does not prove that effective policy permits execution.

Generated handlers invoke the installed Cove binary with `args: ["claude-hook"]`, a five-second timeout and `onFailure: "continue"`. Paths remain executable paths rather than shell expressions. Existing handlers remain separate and continue to own their normal decisions. Current Claude Code with `prompt_id` hook support and executable argument arrays is required; the locally inspected CLI was version 2.1.334.

The configuration model follows the official [hook setup guide](https://code.claude.com/docs/en/hooks-guide).

## Observed behavior

| Hook | Cove behavior |
| --- | --- |
| UserPromptSubmit | Working; reopens the existing ticket on a fresh prompt. |
| Stop | Review; never automatic Done. |
| StopFailure | Paused with interrupted execution. |
| SessionStart / SessionEnd | Unknown execution, retaining the ticket column. |

These are main-session hooks. `session_id` identifies the conversation; `prompt_id` identifies its turn. Subagent callbacks are ignored. Cove uses the [documented hook payload](https://code.claude.com/docs/en/hooks#common-input-fields), receives bounded JSON on stdin, and emits no hook decision or context on stdout. Errors exit with code 1, never the blocking code 2.

Approvals, questions and user interruptions are not inferred. A hard crash can omit SessionEnd. This adapter has no live health check or reconnect reconciliation; execution describes the last received evidence, and Cove startup marks it unknown. Other Stop hooks can continue work after a response boundary. Repeated callbacks of the same event kind within one prompt are intentionally deduplicated, including Stop continuations. A new prompt establishes the next authoritative start.

## Local contract and verification

`cove claude-hook` accepts one JSON object on stdin, bounded to 256 KB. Only the five listed hooks are mapped. Turn events require a valid `prompt_id`; missing turn identity produces an explicit error instead of an invented lifecycle. Session events can omit it. Standard event validation applies to session and prompt identifiers.

Event identity is a SHA-256 digest of the session ID, prompt ID and hook name. Changes to private payload text do not bypass deduplication or reopen Done. No prompts, assistant messages, approval previews or transcript files are read from disk or stored. Titles use the project folder name and a generic harness label. Session-end reconciliation updates execution independently of deduplication, including when no prompt ID is present. Hook arrival supplies receipt ordering; arbitrarily delayed unseen starts cannot be ordered independently of the source.

The board, Inbox, filters and notch surface include CLAUDE CODE. Return actions copy `claude --resume <session-id>` without executing it. Claude tickets remain distinct from Cairn and Codex tickets even when their identifiers match.

Tests cover mapping, ignored subagents, invalid identifiers, absent prompt IDs, secret exclusion, replay identity, preserving existing hooks, disabled/filtered handlers and the real CLI through separate processes. The CLI workflow covers Review, manual Done, fresh-turn reopening, failure, session end and three-harness identity separation. Live agent execution, actual hook delivery and effective managed-policy behavior remain unverified.

Related files: `src/infrastructure/claude.rs`, `src/infrastructure/claude_setup.rs`, `src/main.rs`, `src/domain/ticket.rs`, `src/presentation/desktop.rs`, `tests/cli.rs`.

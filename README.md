# Cove

A local macOS companion for agent conversations. A durable ticket board shows what is working, what needs you, and what is ready to review. Chat and approvals stay in the originating harness.

Rust owns the application, ticket rules, SQLite storage and adapters. The board uses egui; the notification surface is a native, nonactivating AppKit panel. No web runtime, chat implementation, cloud service or telemetry is included.

The visual system follows Vale SPEC 01 / V1.1 and its Cove board and notch patterns: Concrete grid, Ink surfaces, Bay accents, and bundled Chakra Petch, Inter, and JetBrains Mono. See the [brand validation](docs/features/desktop.md#vale-brand-validation) for scope and remaining checks. The five states follow [PLAN.md](PLAN.md). Inline approvals in the mockup are replaced by Open and Later, as required by the plan.

## Run

Requires macOS, Xcode Command Line Tools and Rust 1.95 or newer. The current development target is macOS arm64; other platforms have not been verified.

```sh
cargo run --locked
```

Preview the design without touching real tickets, settings or integrations:

```sh
cargo run --locked -- --demo
```

Use **NOTCH** to preview the native attention panel. Demo tickets are held in memory and clearly labeled. Production starts with an empty board; open **HARNESSES** to connect integrations. Closing the board keeps Cove in the menu bar. Use **COVE → Quit Cove** to exit.

## Build the app

Requires Task v3. Quit Cove before replacing an installed copy, then build and install the release app:

```sh
task install
```

This builds and signs `dist/Cove.app`, then copies it to `/Applications/Cove.app` using the same workflow as Rill. Reopen the installed app to use the new binary. Installation preserves Cove's local data and does not launch or quit the app.

Use `task package` to build the bundle without installing, `task install PROFILE=debug` for a debug bundle, or `task install INSTALL_DIR="$HOME/Applications"` for a personal installation. The existing `./scripts/package.sh` remains available without Task. Bundles have a local ad hoc signature, without Developer ID signing or notarization. Commands use the lockfile; set `CARGO_NET_OFFLINE=true` when dependencies are already cached and network access is unavailable. See [development tasks](docs/features/development.md) for all commands.

## Connect

**Cairn:** choose the Cairn library folder under **HARNESSES** and select **CONNECT**. If you start Cairn using a shell function, use the function's `--root` directory, not the function text or your current project directory. Cove prefills `~/code/cairn` when its host token exists. It reads that library's private `.cairn/host-token` and polls the existing loopback host, on port 4317 by default. It issues GET requests only. The port is editable. The host must already be running. Return links use the host's browser UI; its normal browser pairing still applies.

Equivalent CLI setup:

```sh
./target/debug/cove connect-cairn /absolute/path/to/cairn
./target/debug/cove poll-cairn
```

**Codex:** add the following at the top level of your user `~/.codex/config.toml`, using the actual installed binary path, then restart Codex:

```toml
notify = ["/Applications/Cove.app/Contents/MacOS/cove", "codex-notify"]
```

Cove reads the user configuration and shows **CONFIGURED** when a Cove hook already exists. Do not add a duplicate `notify` key. If a different handler exists, **COPY CONFIG** supplies a combined entry using `codex-notify --forward` so that handler continues receiving the original payload. Replace the existing entry with that combined entry, then restart Codex. **RECHECK CONFIG** refreshes detection. Configuration is read from `$CODEX_HOME/config.toml` when set, otherwise `~/.codex/config.toml`; Cove never edits it. Copied commands prefer the installed `/Applications/Cove.app` binary when present.

The documented hook supplies successful completion only; running state, approval detection, interruptions and automatic reopening of Done are unavailable through this adapter. **COPY RESUME** copies `codex resume <thread-id>`; Cove never runs that command.

**Claude Code:** open **HARNESSES → CLAUDE CODE → COPY HOOKS CONFIG**. Merge the copied `hooks` object into `~/.claude/settings.json`, keeping the file's other settings, then restart Claude Code. Existing user hooks are included in the copied object. **RECHECK CLAUDE CONFIG** recognizes installed hooks and reports when hooks are disabled. The adapter tracks main-session prompt starts, finished responses, API failures and session start/end. It copies `claude --resume <session-id>` to return to a conversation. Approvals, questions, Ctrl+C and hard crashes are not tracked in this initial adapter. See [Claude Code setup and limitations](docs/features/claude-code.md).

## Verify

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Tests cover ticket transitions, pending input, stale events, cross-harness identity, SQLite restart and replay, reconciliation, private files, single-instance locking and the real CLI with disposable data directories. Cairn protocol fixtures exercise the adapter without an account or running agents. Headless egui checks verify that all three desktop pages fit 900×640 and 1440×900 windows with populated and empty content, a full background and a pinned footer. They also check measured navigation centering, visible logo/wordmark alignment and the minimum-width filter toolbar.

The logo in `assets/cove.svg` uses Vale’s canonical 48×48 notched-screen and ticket-slot geometry. Generated PNGs share it across the board, native panel, menu bar template and application icon. Packaging includes `Cove.icns` for Finder; the egui viewport supplies Cove's icon for eframe's Dock update. Installation refreshes the installed bundle's modification time and Launch Services registration. Quit Cove, run `task install`, then reopen the installed app when updating icons. `task icons` regenerates these assets using ImageMagick, Python 3 and macOS `sips`. Ordinary builds use the checked-in assets. Chakra Petch, Inter, and JetBrains Mono are embedded with their OFL licenses. The native panel registers these fonts for the current process; a registration failure reports a diagnostic and keeps system-font fallbacks available.

Interactive inspection confirmed layout defects in the previously installed app; the rebuilt layout passes geometric checks but could not be visually rechecked because the UI inspector could not reacquire its window. Actual notifications, keyboard/accessibility behavior, full-screen and multi-monitor placement still need an interactive hardware pass. A live local Cairn connection and real Codex or Claude Code hook delivery have not been exercised. See the [desktop guide](docs/features/desktop.md) for layout and framework decisions and the [capability matrix](docs/features/integrations.md) for precise support and evidence.

## Local data

Normal state is stored in `~/Library/Application Support/Cove`, with directory permissions 700 and file permissions 600. `COVE_DATA_DIR` selects another absolute private directory, including for CLI hook processes. SQLite stores tickets and at most 10,000 recent event identities. Settings contain the Cairn path, port and notification preference; the host token is read from Cairn and never copied into Cove storage.

**REMOVE LOCAL TICKETS** asks for confirmation before deleting Cove tickets and replay identities. Disconnect Cairn first to prevent active conversations being discovered again. Removing tickets does not delete harness conversations. New hook events can create tickets again. OS backups and filesystem snapshots are outside this deletion boundary.

See [documentation](docs/README.md), [integration contract](docs/features/events.md) and [security changelog](docs/security/CHANGELOG.md).

# Desktop board and attention

## Presentation

The Rust egui board follows the reference images' black, off-white, blue and grid treatment. Bundled Chakra Petch and Share Tech Mono replace machine-dependent display fonts. The shared logo preserves the narrow top notch and low rectangular opening from the references; its transparent bitmap replaces the earlier solid polygon. The native panel shows the same mark, the menu bar uses its template silhouette with an optional attention count, and both the running Dock icon and packaged Finder icon use a blue mark on a black rounded tile. The root viewport explicitly supplies the app icon so eframe's deferred Dock update keeps Cove's branding. Installation refreshes the destination bundle's Launch Services registration for Finder's icon metadata.

The navigation group is measured and centered against the full window independently of the brand and local-status badge. The logo aligns vertically with the wordmark's visible glyph bounds. Project and harness filters share a separate toolbar; column headings, card metadata and controls use consistent row heights and vertical alignment. The page background fills the window, the footer stays 28 points above its bottom edge, and page content scrolls within the remaining space. An empty Inbox shows a bordered All clear panel without collapsing the page.

The board has five fixed columns: Needs you, Working, Review, Paused and Done. Narrow windows scroll horizontally instead of compressing cards below a usable width. Project and harness filters apply to the board and Inbox. Inbox retains all Needs you and Review tickets, including notifications dismissed with Later.

Cards show a stable local ticket number, harness, title, project, age, execution status and a bounded status reason. Bars identify state; they are not fabricated progress percentages. Completion becomes Review. Done is an explicit user decision. Pause changes tracking state without stopping the harness, and cannot hide unresolved input. A later authoritative lifecycle event can update a manually paused ticket.

Opening Cairn constructs a numeric-loopback URL and a validated chat ID fragment. Codex and Claude Code offer copyable resume commands. There is no shell execution in ticket return actions, embedded chat or inline approval flow. A missing Cairn origin falls back to copying a resume command; the terminal executable must be installed and used within the appropriate workspace. All three harnesses have filter controls and badges.

The HARNESSES screen labels Cairn's input as a library folder and explains that shell-function users should supply its `--root` path. It prefills the conventional `~/code/cairn` folder when a host token exists, without connecting until the user selects Connect. Codex setup detects an existing Cove hook, offers a combined entry for another handler, and never modifies user configuration. Recheck config refreshes the status. The screen also controls automatic notch notifications and removes local tickets after an explicit confirmation. Demo mode uses an isolated in-memory database, does not start adapters and does not save settings. Demo automatic notifications start disabled; NOTCH previews the panel.

The Claude Code setup card detects its five lifecycle handlers and disabled hooks in the default user settings. Copy hooks config includes existing user hook entries while leaving other settings out. The adapter tracks Working, Review, failure and unknown execution; approvals and user interrupts remain explicit limitations. The [Claude Code guide](claude-code.md) describes setup and evidence.

## Native surface

An AppKit `NSPanel` uses the nonactivating panel style and is displayed without making it key. It is centered below the menu bar in the selected screen's visible frame. This gives screens with and without a notch the same fallback. The frame is recomputed as screen geometry changes. Its collection behavior requests all Spaces and auxiliary full-screen presentation; this has not been hardware-certified.

New attention shows a small notification with the harness, title and return action for four seconds. Completion notifications then disappear, leaving the ticket in Review and Inbox. Input requests collapse into a compact island showing the unresolved waiting count. The compact island remains until the input is resolved or its notification is dismissed; clicking it opens the details. New events restart the four-second preview, with input taking priority when several notifications arrive together. Refreshing, reordering or removing existing notifications does not restart the timer.

The compact island, DETAILS, menu bar and NOTCH control open the full panel, which displays up to three notifications, prioritizing input over review. This explicitly opened panel stays open until hidden. Its waiting count includes all notifications; Open board exposes the rest. Open returns to the harness or copies its resume command. Later persists dismissal while leaving the ticket in its column. Hide suppresses the current group until a genuinely new attention event arrives. New activity that does not request attention does not reopen a hidden panel.

The native surface has rounded corners and uses a 240 ms eased transition for appearance, collapse and dismissal, with a short slide and fade when appearing or disappearing. Animation runs without blocking the UI and is skipped when macOS Reduce Motion is enabled. Automatic notifications can still be disabled in HARNESSES; manual previews remain available.

The menu bar remains available when the board is closed. Quit exits Cove without controlling harness processes. One production desktop process may own a data directory at a time; hooks can continue writing events to that database. The board refreshes every second, and Cairn polling runs on a separate worker. An unresponsive Cairn host does not block the UI or Codex CLI ingestion.

The panel is a custom application surface, not a Notification Center notification. Its switch in HARNESSES controls automatic display. It does not claim integration with macOS Focus or Notification Center preferences. An OS-notification bridge is deferred pending real hardware behavior checks.

## Framework choice

egui was selected to deliver the initial Rust desktop slice quickly. A comparative framework evaluation was not performed, and the alignment defects were application layout mistakes rather than demonstrated framework limits. The current cleanup keeps the existing presentation layer and adds checks for the reported geometry.

[GPUI](https://gpui.rs/) is a GPU-accelerated Rust framework with CSS-inspired layout and a hybrid retained/immediate model, making it a plausible alternative for a future presentation rewrite. Its [repository documentation](https://github.com/zed-industries/zed/tree/main/crates/gpui) describes a pre-1.0 API with frequent breaking changes. [Rune](https://github.com/anomalyco/rune) provides native GPU rendering and headless screenshots, element inspection and scripted input, which are relevant to automated visual checks. It is pre-release and currently requires development revisions and workspace patches. Neither alternative has been benchmarked or prototyped for Cove; no framework migration is included in this cleanup.

## Privacy and validation

Standard adapter notifications use titles and generic reasons, without question bodies, approval previews, input messages or result excerpts. Custom event producers are responsible for keeping their bounded title and reason fields appropriate for display.

egui's AccessKit support is enabled and board controls use focusable widgets. The native panel uses AppKit text fields and buttons. Headless layout checks verify that populated and empty board, Inbox and HARNESSES pages fit 900×640 and 1440×900 windows, including status messages, a full background and a pinned footer. Additional checks verify actual painted navigation and logo alignment at widths of 900, 1440 and 1920 points and toolbar fit at the minimum window width.

Automated island tests cover completion expiry without changing ticket state, persistent input followed by resolution, notification priority and timer resets, hiding, manual previews and disabled automatic notifications. Transition checks cover frame and opacity interpolation.

An isolated native preview with temporary tickets confirmed completion expiry while keeping the Review ticket, a persistent compact input island with the board closed, clicking the island to expand details, and Hide dismissal. The board and compact surface were visually inspected. Keyboard navigation, VoiceOver, focus preservation, reduced-motion system settings, animation smoothness, actual notch alignment, screen changes and full-screen behavior still require an interactive validation pass. Native nonactivation flags and the Reduce Motion branch are implementation evidence, not proof of those hardware outcomes.

Related code: `src/presentation/desktop.rs`, `src/presentation/island.rs`, `src/presentation/macos.rs`, `src/infrastructure/settings.rs`.

## Vale menu integration

The normal desktop publishes its current Open board, show/hide notch, and Quit menu through `~/Library/Application Support/Vale/cove.sock`. Vale mirrors that native menu and routes selections through the existing `NativeAction` handling; ticket rules, polling, durable data and the attention panel remain owned by Cove. The demo never publishes this endpoint.

The original icon hides while Vale renews a five-second lease and returns on the next UI tick after expiry if Vale quits, crashes or disconnects. Cove continues running independently. Rebuild/install and reopen Cove to enable this integration. The adapter is self-contained and adds no dependency or build requirement on the Vale repository.

`presentation/vale.rs` validates a private same-user socket directory, bounded JSON, exact request schemas, current process sessions, enabled/current action IDs, and queued-action deadlines. Replies acknowledge dispatch through Cove's UI. Failed bridge initialization reports a diagnostic and leaves the original icon and controls working. Tests cover disabled/stale IDs, input bounds and UI acknowledgement.

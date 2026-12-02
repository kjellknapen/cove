# Development, packaging and installation

The root `Taskfile.yml` follows Rill's local development workflow. It requires Task v3, Rust and Xcode Command Line Tools on macOS. Tasks run from the repository root, including when invoked from a child directory.

| Command | Behavior |
| --- | --- |
| `task` | List available tasks. |
| `task dev` | Build and run the development app. |
| `task build` | Build `target/debug/cove`. |
| `task release` | Build `target/release/cove`. |
| `task test` | Run Rust tests. |
| `task check` | Check formatting, run Clippy with warnings denied, then run tests. |
| `task fmt` | Format Rust sources. |
| `task icons` | Regenerate logo PNGs and `Cove.icns`; requires ImageMagick, Python 3 and macOS `sips`. |
| `task package` | Build and sign a release bundle at `dist/Cove.app`. |
| `task install` | Package a release bundle and copy it to `/Applications/Cove.app`. |
| `task install PROFILE=debug` | Package and install a debug bundle. |

Quit Cove before replacing its installed bundle. After `task install`, reopen `/Applications/Cove.app` to use the new binary. Installation uses `ditto`, retains `dist/Cove.app`, and overwrites the destination bundle's matching files. It then updates the installed bundle's modification time and registers that specific bundle with macOS Launch Services so Finder can refresh its icon metadata. Registration is best effort: if Launch Services is unavailable or refuses the scan, installation emits a warning and leaves the successfully copied app in place. It does not launch or quit Cove, alter its local tickets/settings, install hooks, or change the signature to a notarized distribution signature. Both profiles use the same destination app name.

`INSTALL_DIR` defaults to `/Applications`. To install in your personal Applications folder:

```sh
task install INSTALL_DIR="$HOME/Applications"
```

Task shell-quotes the profile and destination, including paths containing spaces. Packaging rejects profiles other than `release` or `debug`. Commands run sequentially and stop on failure, so an unsuccessful package build does not proceed to installation. Set `CARGO_NET_OFFLINE=true` to use cached dependencies without network access.

The existing `scripts/package.sh` owns Cargo builds, bundle assembly and ad hoc signing; the Taskfile delegates to it. The checked-in `assets/Cove.icns` is copied into bundle resources and referenced by `CFBundleIconFile`. `scripts/generate-icons.sh` derives app, panel/header and monochrome menu bar assets from `assets/cove.svg`. It writes a standard PNG-backed ICNS container and verifies that macOS recognizes the format. Ordinary packaging does not need ImageMagick or Python.

Chakra Petch Bold and Share Tech Mono are embedded from `assets/fonts/` with their OFL licenses. The header uses the same logo bitmap as the native panel, and the menu bar uses its alpha silhouette as a macOS template image. The root egui viewport explicitly supplies `Cove.png` as its icon. eframe applies it to the macOS Dock through AppKit, including for development launches outside a bundle. Setting it only during Cove's native-panel initialization was insufficient because eframe subsequently replaced it with its default egui icon. Finder uses the bundle's separate `Cove.icns` resource; the install-time registration refresh is scoped to the installed Cove bundle and does not reset system-wide icon caches or restart Finder or the Dock. Relevant files are `Taskfile.yml`, `scripts/package.sh`, `scripts/generate-icons.sh`, `assets/Info.plist`, `src/presentation/desktop.rs`, `src/presentation/branding.rs` and `Cargo.toml`.

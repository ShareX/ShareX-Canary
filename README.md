<p align="center">
  <a href="https://getsharex.com">
    <img src="./assets/icon.png" alt="ShareX Canary Icon" width="128" />
  </a>
</p>

<h1 align="center">ShareX Canary</h1>
<p align="center">
  Bleeding-edge cross-platform screen capture, file sharing, and productivity suite built in pure Rust with Native Shell (NSH).
</p>

<div align="center">
  <a href="https://github.com/ShareX/ShareX-Canary/actions/workflows/rust.yml"><img src="https://img.shields.io/github/actions/workflow/status/ShareX/ShareX-Canary/rust.yml?branch=develop&label=CI%20%28develop%29" alt="CI Status (develop)" /></a>
  <a href="./LICENSE.txt"><img src="https://img.shields.io/github/license/ShareX/ShareX-Canary?label=License&color=brightgreen" alt="GPL-3.0-or-later License" /></a>
  <a href="https://github.com/ShareX/ShareX-Canary/releases"><img src="https://img.shields.io/github/v/release/ShareX/ShareX-Canary?include_prereleases&label=Canary&color=blue" alt="Canary Releases" /></a>
  <a href="https://discord.gg/ShareX"><img src="https://img.shields.io/discord/194170124859736065?label=Discord" alt="Discord" /></a>
</div>

<br>

> **Looking for what makes Canary different?** Read [CANARY_DIFFERENCES.md](CANARY_DIFFERENCES.md) for the live side-by-side comparison with [`ShareX-GPUI`](https://github.com/ShareX/ShareX-GPUI), shipped Canary experiments, open feature PRs, and `ShareX/nsh` fork patches.

## What Is ShareX Canary?

`ShareX-Canary` is the bleeding-edge testbed for new ShareX desktop architecture and UX ideas across **Windows**, **macOS**, and **Linux**. It runs a pure-Rust **Native Shell (`ShareX/nsh`)** UI stack (built with `default-features = false` so no JavaScript VM is shipped) on top of ShareX's shared Rust domain crates.

| Repository | Primary Branch | Role | UI Stack |
|---|---|---|---|
| **[ShareX Blood](https://github.com/ShareX/ShareX-Blood)** | `main` | More experimental than Canary; standalone binaries rewritten tool by tool in Blood | Blood `ui` (`ShareX/blood`, Blood Sheet native windows) |
| **ShareX Canary** (`ShareX/ShareX-Canary`) | `develop` | Bleeding-edge architecture and UX testbed | Native Shell (`ShareX/nsh`), pure Rust (native controls + WGSL shaders) |
| **[ShareX GPUI](https://github.com/ShareX/ShareX-GPUI)** | `rust` | Cross-platform Rust release line for proven changes | `gpui-kit` + `gpui-fast` |
| **[ShareX](https://github.com/ShareX/ShareX)** | `master` | Classic C# ShareX application | .NET / Windows |

Canary uses its own app icon and separate `sharex-canary` data directory so you can run it side-by-side with `ShareX-GPUI` or C# ShareX without clobbering settings.

## Canary Highlights

For the full, always-current breakdown of shipped features, open experiments, and differences from `ShareX-GPUI`, see **[CANARY_DIFFERENCES.md](CANARY_DIFFERENCES.md)**. Key highlights on `develop` include:

- **Native Shell (NSH) UI stack:** 6 `sharex-nsh-*` UI crates over 24 shared pure-Rust domain crates, using native OS controls and WGSL shaders with zero embedded JS runtime.
- **Unified History Workspace:** Combines the Main Window, History, and Image History into a single fast view (`Grid`, `Grid + Preview`, `List + Preview`) backed by SQLite WAL indexed paging, debounced search and filters, inline Undo Delete, and lazy Stats.
- **Catalog-First Multi-Instance Destinations:** A 3-tab workspace (`My Destinations`, `Routing`, `Custom Uploaders`) that shows only the destinations you add, supports multiple named instances per provider, routes uploads through `FileTypeRoutes.json`, and includes built-in `Import from ShareX...`.
- **GPU Restart Transition FX:** Smooth WGSL shader transition (`Optical Aperture & Prism Shutter`) for update restarts, paired with A/B slot update plumbing (`sharex-updater`).
- **Native Desktop Integration (`ShareX/nsh` fork):** Wayland `zwlr_layer_shell_v1` capture overlays, `Key::PrintScreen` global hotkeys, Hyprland IPC hotkey and tray-focus bridges, in-memory RGBA region magnifier blitting, and X11 floating window support.

## Core Features

- **Screen Capture & Recording:** Fullscreen, active window, active monitor, region capture, scrolling screenshot, last/custom region, screen recording, GIF recording, and auto capture.
- **Built-in Image & Photo Editors:** Inline region annotation, post-capture Image Editor (shapes, arrows, text, step numbers, blur, pixelate, spotlight, smart eraser, crop, beautifier, effects), and a layer-based Photo Editor (brushes, selections, masks, adjustment layers, filters, editable project files).
- **Upload Automation & Workflows:** Upload images, text, files, folders, clipboard content, and URLs to built-in cloud/storage destinations (Amazon S3, Cloudflare R2, Google Cloud Storage, FTP/SFTP, and more) or custom `.sxcu` uploaders, chained with configurable hotkeys and after-capture / after-upload tasks.
- **Productivity Tools:** Color picker and screen color picker, ruler, pin to screen, OCR, background remover, QR code scanner/generator, hash checker, metadata viewer/stripper, image studio (combiner, splitter, converter, resizer, comparer, watermark, thumbnailer, icon converter), video/GIF converter and trimmers, directory indexer, clipboard viewer, window inspector, display diagnostics, monitor test, and network monitor.

## Platform Support

| Platform | Native Shell Backend | Notes |
|---|---|---|
| **Windows** | Win32 / Direct2D + WGSL | Native tray, global hotkeys, DXGI capture, A/B slot self-updater |
| **macOS** | AppKit + Metal / WGSL | Native menus/tray, Apple Silicon ONNX Runtime support for OCR & Background Remover |
| **Linux** | GTK 4 + WGSL (Wayland & X11) | `zwlr_layer_shell_v1` overlays, Hyprland IPC hotkeys & tray focus, X11 `_NET_WM_STATE_ABOVE` floating windows |

See [docs/rust/PLATFORMS.md](docs/rust/PLATFORMS.md) for detailed platform notes.

## Building and Running from Source

Install the current Rust toolchain (`edition = "2024"`) and platform system packages (for Linux dependencies, see [.github/workflows/rust.yml](.github/workflows/rust.yml) and [docs/rust/DEVELOPMENT.md](docs/rust/DEVELOPMENT.md)).

```sh
# Build the main ShareX Canary binary
cargo build --locked -p sharex

# Run in portable mode (keeps settings/captures inside the build folder)
cargo run --locked -p sharex -- -portable

# Run in an isolated sandbox (no writes to your real profile)
cargo run --locked -p sharex -- -sandbox

# Run the full workspace test suite
cargo test --workspace --locked
```

Additional helper binaries in the workspace:

- `sharex-trigger` (`cargo build --locked -p sharex-trigger`): lightweight IPC hotkey trigger client for compositor shortcuts (Wayland/Hyprland/X11/macOS).
- `sharexcli` (`cargo build --locked -p sharexcli`): command line uploads for scripts and agents, with JSON output and stable exit codes. See [docs/SHAREXCLI.md](docs/SHAREXCLI.md).
- `sharex-native-messaging-host` (`cargo build --locked -p sharex-native-messaging-host`): browser extension native messaging host for Chrome and Firefox.

Use `-portable` or `-sandbox` while developing so you do not overwrite your personal ShareX configuration.

## Workspace Layout & Documentation

- **[CANARY_DIFFERENCES.md](CANARY_DIFFERENCES.md):** Live guide to Canary-exclusive features, open experiments, `ShareX/nsh` fork patches, and `ShareX-GPUI` differences.
- **[docs/rust/ARCHITECTURE.md](docs/rust/ARCHITECTURE.md):** Crate boundaries across the 24 shared domain crates and 6 `sharex-nsh-*` UI crates.
- **[docs/rust/DEVELOPMENT.md](docs/rust/DEVELOPMENT.md):** Local development, packaging, ONNX Runtime setup, and third-party notices.
- **[docs/rust/PLATFORMS.md](docs/rust/PLATFORMS.md):** Windows, macOS, and Linux (Wayland / X11) backend details.
- **[docs/rust/STATUS.md](docs/rust/STATUS.md)** & **[docs/rust/FEATURES.md](docs/rust/FEATURES.md):** Area status and cross-platform feature checklist.
- **[AGENTS.md](AGENTS.md):** Branching, localization, Conventional Commits, and pull request rules (any PR adding or graduating a Canary-exclusive feature updates `CANARY_DIFFERENCES.md` in the same PR).

## Links

- **Website:** https://getsharex.com
- **Canary Releases:** https://github.com/ShareX/ShareX-Canary/releases
- **Canary Differences:** [CANARY_DIFFERENCES.md](CANARY_DIFFERENCES.md)
- **ShareX Blood:** https://github.com/ShareX/ShareX-Blood
- **ShareX GPUI:** https://github.com/ShareX/ShareX-GPUI
- **Classic ShareX (C#):** https://github.com/ShareX/ShareX
- **Documentation:** https://getsharex.com/docs/keybinds
- **Discord:** https://discord.gg/ShareX
- **Donate:** https://getsharex.com/donate

## License

ShareX Canary is free and open source software licensed under [GPL-3.0-or-later](./LICENSE.txt).

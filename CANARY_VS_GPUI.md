# ShareX-Canary vs ShareX-GPUI

`ShareX-Canary` is our bleeding-edge testbed for new ShareX architecture and UX ideas, starting with the switch to Native Shell (NSH). `ShareX-GPUI` (on the `rust` branch) is the GPUI release line that ships proven changes to users.

**Last updated:** 2026-12-20

## At a Glance

| Area | ShareX-Canary (`ShareX/ShareX-Canary`) | ShareX-GPUI (`ShareX/ShareX-GPUI`) |
|---|---|---|
| **Role** | Bleeding-edge testbed for new architecture and UX | GPUI release line |
| **Primary Branch & Version** | `develop`, `v0.4.0` | `rust`, `v0.4.1` |
| **UI Engine** | Native Shell (`ShareX/nsh`), pure-Rust (no JS VM), GTK4/native controls + WGSL shaders | `gpui-kit` `1.0.0` + `gpui-fast` custom-drawn UI |
| **UI Crates** | 6 `sharex-nsh-*` crates (GPUI crates removed in PR #2033) | 7 GPUI crates (`sharex-ui`, `sharex-region`, `sharex-editor`, `sharex-history-ui`, `sharex-photo-editor-ui`, `sharex-app`, `sharex-panic`) |
| **App Identity & Icon** | Dedicated ShareX Rust NSH icon (PR #2035), `sharex-canary` data dir | Standard ShareX GPUI icon and data dir |
| **Update Experience** | GPU restart FX shipped; Chrome-style silent background A/B staging with 1-click restart (PR #2036, in review) | Shares `sharex-updater` slots and manifests, but asks Yes/No before downloading |
| **History Workspace** | Unified workspace combining Main, History, and Image History with SQLite WAL paging (PR #2037, in review) | Separate Main, History, and Image History windows |
| **Destination Settings** | Catalog-first, multi-instance 3-tab workspace with built-in ShareX import (PR #2038, in review) | Classic provider-list destination settings |

## Bleeding-Edge Features in ShareX-Canary

### Shipped on `develop`

- **Native Shell (NSH) UI & Full GPUI Removal** ([PR #2033](https://github.com/ShareX/ShareX-Canary/pull/2033), `01a0591ff`, plus Waves 6-10 parity):
  - *What changed:* Removed all GPUI UI crates and promoted the pure-Rust Native Shell (`ShareX/nsh`, with `default-features = false` so no QuickJS JavaScript VM is shipped) to the primary `sharex` binary.
  - *Why it matters:* Gives ShareX native platform controls, smaller and cleaner UI dependencies, and a single UI stack to iterate on.
- **Dedicated Canary App Icon** ([PR #2035](https://github.com/ShareX/ShareX-Canary/pull/2035), `1876b2200`):
  - *What changed:* Replaced the generic icon with a distinct ShareX Rust NSH icon across the system tray, bundled assets, and About window.
  - *Why it matters:* Makes it obvious at a glance whether you are running Canary or ShareX-GPUI side by side.
- **GPU Restart Transition FX** (`743eb9f0b`, `e5a7282ca`):
  - *What changed:* Added an animated Optical Aperture & Prism Shutter transition powered by a native GPU WGSL shader when restarting for an update (with a live preview button in Settings).
  - *Why it matters:* Turns an abrupt window close/relaunch into a smooth, unmistakable visual handoff.
- **Parity Benchmarking Harness** (`benchmarking/parity` workspace member):
  - *What changed:* Added a dedicated workspace crate for measuring NSH vs GPUI runtime and UI parity.
  - *Why it matters:* Keeps performance and behavior comparisons repeatable as new Canary features land.

### In Review (Open PRs)

- **Chrome-Style Silent Background A/B Updater & About Window Parity** ([PR #2036](https://github.com/ShareX/ShareX-Canary/pull/2036)):
  - *What changed:* Checks for updates off-thread as soon as the About window opens, silently downloads and verifies SHA-256 checksums, stages the update into the inactive A/B slot on the Windows launcher and signed macOS `.app`, and shows a one-click `Restart to Update...` button (`Install update` for Program Files installs; notify-only link on Linux).
  - *Why it matters:* Updating feels like Chrome: no modal prompts blocking your workflow. By contrast, `ShareX-GPUI` shares `sharex-updater` slots and manifests but still asks Yes/No before downloading.
- **Unified History Workspace** ([PR #2037](https://github.com/ShareX/ShareX-Canary/pull/2037)):
  - *What changed:* Merges the Main Window, History, and Image History into one workspace with `Grid`, `Grid + Preview`, and `List + Preview` views. Backed by SQLite WAL indexed paging (`idx_history_datetime_id`, 60 rows/page, non-blocking async startup, ~0.094 ms median on 10k rows), a 2-worker LIFO thumbnail/preview LRU cache, debounced search and filters, inline Undo Delete, and lazy `Stats`.
  - *Why it matters:* One fast window for live captures and past items instead of juggling three separate windows as in `ShareX-GPUI`.
- **Catalog-First, Multi-Instance Destination Settings** ([PR #2038](https://github.com/ShareX/ShareX-Canary/pull/2038)):
  - *What changed:* Introduces a 3-tab workspace (`My Destinations`, `Routing`, `Custom Uploaders`) that shows only the destinations you added from a searchable catalog. Supports multiple named instances per provider (for example, separate Amazon S3 configs for Images vs Text) with 1-click Duplicate, built-in `Import from ShareX...` with sealed secrets, and wires all GUI uploads through `FileTypeRoutes.json`.
  - *Why it matters:* Cuts out the clutter of dozens of unused providers while making multi-account and per-file-type routing first-class.

## Linux / Native Shell Fork Enhancements (`ShareX/nsh`)

`ShareX-Canary` pins our `ShareX/nsh` fork (`fork/v0.10.1`, documented in `ShareX/nsh` `PATCHES.md`) to cover desktop behaviors upstream NSH does not yet ship:

| # | Area | Plain-English Summary | Canary Pin Status |
|---|---|---|---|
| 1 | Wayland overlays | Uses `zwlr_layer_shell_v1` so full-screen capture overlays appear above bars and docks with exclusive keyboard input. | Shipped (`0def37401`) |
| 2 | Print Screen key | Adds `Key::PrintScreen` support for global hotkeys across platforms (merged upstream in `v0.10.1`). | Shipped (upstream `v0.10.1`) |
| 3 | Hyprland hotkeys | Bridges global shortcuts over Hyprland's IPC socket so portal-bound hotkeys actually fire on Hyprland. | Shipped (`0def37401`) |
| 4 | Region magnifier | Lets canvases composite in-memory RGBA image buffers directly so the region magnifier draws without file round-trips. | Shipped (`0def37401`) |
| 5 | Build compatibility | Resolves the `wasm-bindgen` version conflict with `russh-sftp` in the Canary workspace. | Shipped (`0def37401`) |
| 6 | X11 always-on-top | Implements `WindowLevel::Floating` on X11 via runtime `libX11.so.6` EWMH `_NET_WM_STATE_ABOVE` (no-op on Wayland). | Shipped (`0def37401`) |
| 7 | Hyprland tray focus | Falls back to Hyprland IPC focus when tray menu clicks lack an XDG activation token, with guards for covers and new windows. | Merged on `ShareX/nsh` (`ad2220ab0`); Canary pin pending |

## In `ShareX-GPUI`, Not Yet in `ShareX-Canary`

Track reverse drift here so fixes that land in `ShareX-GPUI` are not forgotten on Canary:

| Change | Source in `ShareX-GPUI` | What It Covers |
|---|---|---|
| `v0.4.1` release & manifest seq offset | `9e5138ad8`, `060149f13` | Bumps release version to `v0.4.1` and offsets update manifest sequence numbers above `ShareX-Canary` `v0.4.0`. |
| Photo Editor gradient dithering | PR #49 (`f8a5f0f1f`) | Adds 8x8 ordered dithering for gradients when Dither is enabled so long, low-contrast gradients avoid banding. |
| `fix/audit-sweep` bugfix batch | PR #48 (`da348d9c0`) | Translates Image Editor window title and OCR/record/backup/integration errors, preserves repeated response headers, stops stalled `parec` audio capture, treats macOS `ping` exit status 2 as no reply, caches spotlight blur per strength, and avoids copying already-sized frames in Animated GIF Maker. |

## How We Keep This Updated

- **When opening a Canary-exclusive feature PR:** Add a short entry under **In Review (Open PRs)** explaining what changed and why it matters, and update `Last updated`.
- **When that PR merges to `develop`:** Move its entry from **In Review (Open PRs)** to **Shipped on `develop`**, add the merge commit or PR status, and update the **At a Glance** table if it changes a top-level area.
- **When a feature graduates to `ShareX-GPUI` (or reverse drift is ported into Canary):** Remove it from the divergence lists in the same PR so this page always reflects the true live delta.

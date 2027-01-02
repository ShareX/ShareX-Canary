# ShareX Canary Differences

`ShareX-Canary` is our friendly bleeding-edge testbed for trying out new ShareX architecture and UX ideas, starting with Native Shell (NSH). It runs alongside `ShareX-GPUI` (on the `rust` branch), which is the GPUI release line where proven changes ship to users.

**Last updated:** 2026-12-28

## At a Glance

| Area | ShareX-Canary (`ShareX/ShareX-Canary`) | ShareX-GPUI (`ShareX/ShareX-GPUI`) |
|---|---|---|
| **Role** | Bleeding-edge testbed for trying new architecture and UX ideas | GPUI release line |
| **Primary Branch & Version** | `develop`, `v0.5.1` | `rust`, `v0.4.1` |
| **UI Engine** | Native Shell (`ShareX/nsh` `v0.11.0+sharex.1`), pure-Rust main UI + headless QuickJS (`js-core`) for NSH 0.11 Destination Extensions | `gpui-kit` `1.0.0` + `gpui-fast` custom-drawn UI |
| **UI Crates** | 10 `sharex-nsh-*` crates (GPUI crates removed in PR #2033; `sharex-nsh-video-trimmer`, `sharex-nsh-video-editor`, `sharex-nsh-audio-editor` and `sharex-nsh-media-ui` added) | 8 GPUI crates (`sharex-ui`, `sharex-region`, `sharex-editor`, `sharex-history-ui`, `sharex-photo-editor-ui`, `sharex-video-editor-ui`, `sharex-app`, `sharex-panic`) |
| **App Identity & Icon** | Dedicated ShareX Rust NSH icon (PR #2035), `sharex-canary` data dir (portable builds isolate settings in `<launcher_or_exe_dir>/ShareX`), and side-by-side `ShareX Canary` Windows installer (`AppId`, folder, shortcuts, and mutex) | Standard ShareX GPUI icon, data dir, and `ShareX` Windows installer |
| **Update Experience** | Chrome-style automatic background checks (15 s after startup + every 5 hours), silent A/B staging, top-right header & tray `Restart to update` pill, inline About panel, and GPU restart FX | Shares `sharex-updater` slots and manifests underneath while prompting Yes/No before downloading |
| **History Workspace** | Unified workspace combining Main, History, and Image History with SQLite WAL paging (PR #2037, shipped) | Separate Main, History, and Image History windows |
| **Destination Settings** | Catalog-first, multi-instance 3-tab workspace with built-in ShareX import (PR #2038, shipped) | Classic provider-list destination settings |

## Bleeding-Edge Features in ShareX-Canary

### Shipped on `develop`

- **Native Shell (NSH) UI & Full GPUI Removal** ([PR #2033](https://github.com/ShareX/ShareX-Canary/pull/2033), `01a0591ff`, plus Waves 6-10 parity):
  - *What changed:* Removed the GPUI UI crates from Canary and promoted the pure-Rust Native Shell (`ShareX/nsh`, built with `default-features = false` so no QuickJS JavaScript VM is shipped) to the primary `sharex` binary.
  - *How it feels:* Native OS controls, lighter UI dependencies, and a single UI stack to test new desktop ideas quickly.
- **Dedicated Canary App Icon** ([PR #2035](https://github.com/ShareX/ShareX-Canary/pull/2035), `1876b2200`):
  - *What changed:* Updated the system tray, bundled assets, and About dialog to use the dedicated ShareX Rust NSH icon.
  - *How it feels:* Easy to tell Canary and `ShareX-GPUI` apart at a glance when running both side by side.
- **Windows Installer Built with NSH Setup** (`packaging/windows/get-nsh-setup.ps1`, `packaging/windows/test-setup.ps1`):
  - *What changed:* [NSH Setup](https://github.com/huacnlee/nsh-setup) compiles the same `ShareX-setup.iss` instead of Inno Setup, pinned to one release and its hash. The `Windows installer` workflow updates a published ShareX Canary with it on real Windows, x64 and Arm.
  - *How it feels:* The same pages and questions in a Native Shell window that follows the light or dark mode of Windows.
- **Side-by-Side `ShareX Canary` Windows Installer** (`packaging/windows/ShareX-setup.iss`, `crates/sharex-ipc/src/sys/windows.rs`):
  - *What changed:* Gives the Windows installer its own `ShareX Canary` display name, install folder (`Program Files\ShareX Canary` / `%LOCALAPPDATA%\Programs\ShareX Canary`), shortcuts, context menu subkeys, dedicated `AppId` GUID, and Canary-only app mutex (`APP_MUTEX_NAME`), names all release download files `ShareX-Canary-<version>-<os>-<arch>...` across Windows, macOS, and Linux, makes browser extension registration opt-in, and stops only `{app}\sharex.exe` on uninstall.
  - *How it feels:* Installing, updating, or uninstalling ShareX Canary on Windows leaves an existing ShareX installation untouched.
- **GPU Restart Transition FX** (`743eb9f0b`, `e5a7282ca`):
  - *What changed:* Added an animated Optical Aperture & Prism Shutter transition powered by a native GPU WGSL shader when restarting for an update, with a preview button in Settings.
  - *How it feels:* Gives update restarts a smooth, deliberate visual handoff instead of an abrupt window close and relaunch.
- **NSH 0.11 Destination Extensions** (`crates/sharex-destination-extensions/`, `crates/sharex-uploaders/src/extensions.rs`, `extensions/`):
  - *What changed:* Upgraded Canary to `ShareX/nsh` `v0.11.0+sharex.1` and introduced a headless NSH 0.11 Extension Package host (`nsh/extensions` + `#[native_module("sharex/destinations")]`) that runs destination providers via `Extensions.activate(hostApi)` while streaming file bytes directly through ShareX's native Rust HTTP stack (`host.http.uploadFile` / `host.http.request`). Includes the v1.0 TypeScript extension API declaration (`extensions/api/sharex-destination-api.d.ts`), two reference first-party extensions (`com.getsharex.dest.uguu`, `com.getsharex.dest.hastebin`), automatic discovery of user extensions in `<personal>/extensions/destinations/`, and full integration with `FileTypeRoutes.json`, Destination Catalog, and `My Destinations`.
  - *How it feels:* Uploaders can be built, updated, and isolated as NSH 0.11 extensions without recompiling ShareX, while keeping the main UI pure Rust and streaming large uploads natively. Their requests use the proxy from the settings.
- **Catalog-First, Multi-Instance Destination Settings** ([PR #2038](https://github.com/ShareX/ShareX-Canary/pull/2038), `90631a740`):
  - *What changed:* Adds a 3-tab workspace (`My Destinations`, `Routing`, `Custom Uploaders`) showing only destinations you added from a searchable catalog, first-class multiple instances per provider (for example, separate Amazon S3 configs for Images and Text) with 1-click Duplicate, built-in `Import from ShareX...` with sealed secrets, and wires all GUI uploads through `FileTypeRoutes.json`.
  - The sidebar and tray **Destinations** menus list configured **My Destinations** instances and URL shorteners. Picking an uploader updates its file-type route directly in `FileTypeRoutes.json`.
  - *How it feels:* Keeps setup tidy by showing only what you use while making multi-account and per-file-type routing straightforward.
- **Chrome-Style Silent Background A/B Updater & Inline About Panel** ([PR #2036](https://github.com/ShareX/ShareX-Canary/pull/2036), extended with Chrome-style background scheduling & header/tray pill):
  - *What changed:* Runs automatic background update checks 15 seconds after startup and every 5 hours while running (matching Google Chrome's cadence, reacting immediately when `AutoCheckUpdate` or `UpdateChannel` changes in settings, and also checking on demand when About is opened). Silently downloads, verifies SHA-256 checksums, and stages updates across Windows (A/B launcher slots or installer fallback), Linux (A/B launcher slots or writable AppImage), and macOS (writable `.app` bundle, enforcing Developer ID + notarization continuity on signed builds). As soon as an update is ready, surfaces a one-click `Restart to update` pill in the main window header bar, at the top of the system tray menu, and in the inline About panel (`Install update` for Program Files installs; `New version available` link only for system package managers such as `.deb`, `.rpm`, Flatpak, and Snap). Clicking it sweeps the GPU Optical Aperture restart FX across the main window and relaunches into the new version (and A/B slot installs also promote automatically on next normal quit/relaunch). If a check fails, About shows a **Retry** link, and if GitHub's hourly request limit is the cause it says when to try again and sends no more requests until then, unless you press Retry.
  - *How it feels:* Just like Chrome: updates check, download, and stage quietly in the background without modal popups, then offer a visible one-click restart pill in the top-right bar and tray whenever you are ready. `ShareX-GPUI` keeps About as a separate dialog window and prompts Yes/No before downloading while sharing `sharex-updater` slots and manifests underneath.
- **Unified History Workspace** ([PR #2037](https://github.com/ShareX/ShareX-Canary/pull/2037), `7698cc129`):
  - *What changed:* Combines the Main Window, History, and Image History into one workspace with `Grid`, `Grid + Preview`, and `List + Preview` views. Backed by SQLite WAL indexed paging (`idx_history_datetime_id`, 60 rows/page, zero-blocking async startup, ~0.094 ms median on 10k rows), a 2-worker LIFO thumbnail/preview LRU cache, debounced search and filters, inline Undo Delete, and lazy `Stats`.
  - *How it feels:* One fast window for live captures and past items, whereas `ShareX-GPUI` keeps separate Main, History, and Image History windows.
- **Parity Benchmarking Harness** (`benchmarking/parity` workspace member):
  - *What changed:* Added a dedicated workspace crate for benchmarking NSH runtime and UI parity alongside GPUI.
  - *How it feels:* Keeps performance checks repeatable as new Canary features land.
- **High-Performance GPU Image Editor (`SCIP001`)** (`crates/sharex-nsh-editor/`, `crates/sharex-imaging/`, `docs/proposals/SCIP001-high-performance-nsh-image-editor.md`):
  - *What changed:* Replaced the zoom-scaled monolithic canvas with a viewport-locked `nsh-gpu` (`wgpu`) renderer (`camera.rs`, `gpu_state.rs`, `gpu_viewport.rs`) using 4096 px base tiling, direct premultiplied `below`/`active`/`above` layer textures, WGSL live effects and panel previews, a synchronous `overlay_ver` live vector overlay (`viewport_overlay.rs`) that fixes Freehand visibility during drag, and off-UI-thread Copy/Save/Open with fast no-filter PNG export (`sharex-imaging::save_image_fast`).
  - *How it feels:* Smooth pan, zoom, and live Freehand strokes at high DPI without blocking the UI thread on 4K/8K exports or spiking memory at high zoom.
- **Video Editor on Native Shell** (`crates/sharex-nsh-video-editor/`, `Tools -> Video editor`):
  - *What changed:* Brings over ShareX-GPUI's Video editor. The engine crates (`sharex-video-editor`, `sharex-ffmpeg`, `sharex-media`) are shared code, and the window is rebuilt with NSH: it has the system's title bar and menus where ShareX-GPUI draws its own. The packages carry FFmpeg's libraries on Windows and Linux; on macOS the editor needs an FFmpeg of the same version on the computer. Zooms at clicks need a recording made on Windows, macOS or X11, as Wayland tells no app where the pointer is.
  - *How it feels:* Tracks, transitions, text, zooms, sound and export work as in `ShareX-GPUI`. The simpler Video trimmer below stays for quick cuts.
- **Multi-Clip Video Trimmer** (`crates/sharex-nsh-video-trimmer/`, wired into `Tools -> Video trimmer`):
  - *What changed:* Replaced the single-range Video Trimmer dialog with a full pure-Rust timeline video editor supporting multi-clip open/drop/add, split/join/trim/reorder, frame stepping, keyboard shortcuts, undo/redo, PNG frame export, quality-selectable FFmpeg export, and full 29-language localization.
  - *How it feels:* Quick clip cutting, joining, and frame extraction right inside Canary without leaving ShareX.
- **Image Effects `.sxie` Importer & Online Browser** (`crates/sharex-nsh-app/src/image_effects_browser.rs`, `tool_image_effects.rs`):
  - *What changed:* Added local `.sxie` import (button, CLI/file manager, drag-and-drop) using the safe package extractor with `%ShareXImageEffects%` path normalization across Windows, macOS, and Linux, plus an on-demand online effects browser reading `https://getsharex.com/image-effects.json` (never fetched at startup). Enforces HTTPS + exact `getsharex.com` origin on every redirect hop, plain asset file names, 1 MB/5 MB/25 MB size limits, timeouts, app proxy settings, and ETag disk caching for offline browsing. Local imports append unique names without overwriting; browser loads select already-loaded presets instead of duplicating them.
  - *How it feels:* Browse published effects with previews, search, and category filters, and load one onto the current image in one click.
- **Floating Overlay Screen Recording & Capture/UI Polish** (`crates/sharex-nsh-app/`, `crates/sharex-capture/`, `crates/sharex-record/`):
  - *What changed:* Added click-through `WindowKind::Overlay` floating setup/record bars and dashed region borders, abortable FFmpeg segment concatenation, stalled `parec` audio stream cleanup, Wayland monitor output name adoption for Hyprland window capture, a Clear View confirmation dialog that preserves history and files, and capture/upload flow window polish.
  - *How it feels:* Recording controls float cleanly near the capture region without stealing clicks from the recorded area, and clearing the current task view no longer risks wiping history.
- **Region Capture Crosshair Reticle & XerahS Default File Naming** (`crates/sharex-nsh-region/`, `crates/sharex-core/`):
  - *What changed:* Hid the OS pointer over the capture canvas while moving the theme-accent screen-wide crosshair lines, a 21x21 high-contrast intersection reticle, and the magnifier off the full-screen CPU canvas onto GPU-translated views; updated default file naming patterns (`NameFormatPattern` / `NameFormatPatternActiveWindow`) to `%y%mo%dT%h%mi_%ra{10}` and `%y%mo%dT%h%mi_%pn_%ra{10}` to match XerahS.
  - *How it feels:* Fast mouse movement during region capture shows a crisp target reticle at the crosshair intersection with no visible cursor lag, and saved captures sort chronologically by timestamp out of the box.
- **Toast Window & Quiet Hotkey Failures** (`crates/sharex-nsh-app/src/notification.rs`, `desktop_integration.rs`):
  - *What changed:* Brings over ShareX-GPUI's toast window: it shows after plain screenshots as well as uploads, follows the placement, size, duration, fade and click settings, shows its buttons on hover (with a built-in Copy file path button while the saved file exists), and never takes keyboard focus. Dragging the file out of the toast is not ported. Hotkeys that cannot be registered are named in the status bar and marked red in the start window instead of opening an error window. Deleting a file on Windows now uses the Recycle Bin.
  - *How it feels:* Each capture is confirmed in the corner with its actions one click away, and a hotkey that another app holds no longer interrupts startup.

- **`sharexcli` command line for scripts and agents** (`crates/sharexcli/`, `extensions/destinations/kovaforge/`, [docs/SHAREXCLI.md](docs/SHAREXCLI.md)):
  - *What changed:* Added a console program that uploads files, text and stdin and manages destinations and routes, with `--json` output and stable exit codes, plus a bundled KovaForge Docs destination.
  - *How it feels:* `sharexcli upload notes.md --json` returns a link without opening ShareX.

### In Review (Open PRs)

- **Opt-in OmaSnap Region Capture on Linux/Hyprland** (`crates/sharex-nsh-app/src/omasnap.rs`, `Task settings -> Capture -> Region capture -> Selection`):
  - *What changed:* Adds an opt-in **Use OmaSnap for region capture** setting (`CaptureSettings.RegionCaptureOptions.UseOmaSnap`, default off) shown only on Linux Wayland/Hyprland systems when official upstream `omasnap` (`tobi/omasnap` / `omacom/omasnap`) is detected. Runs upstream `omasnap` with `--save smart` (or `--save --capture-region` when window detection is off), private temporary `OMASNAP_SCREENSHOT_DIR` and `OMASNAP_RECENT_DIR` folders, and `OMASNAP_NOTIFY` unset, with no fork flags required.
  - *How it feels:* Captures stay in OmaSnap's native Hyprland overlay and flow straight into ShareX-Canary's normal after-capture tasks. Pressing Esc cancels cleanly without opening the built-in overlay, and if OmaSnap is unavailable or exits with an error, Canary falls back to its built-in region overlay.

- **Window capture on niri** (`crates/sharex-capture/src/sys/linux/wayland/niri_ipc.rs`):
  - *What changed:* niri is asked for its windows over its IPC socket, and draws the chosen or focused window itself, as it gives no window positions to crop a screen capture by. Needs niri 25.11 or newer.
  - *How it feels:* Capture > Window and Active window work on niri, including windows that are scrolled off screen. niri also copies each such capture to the clipboard, on every version, even with **Copy image to clipboard** off. niri before 26.12 shows its own screenshot notification too.

- **Native Wayland windows on KDE Plasma** (`crates/sharex-capture/src/sys/linux/wayland/kwin_windows.rs`):
  - *What changed:* KWin is asked for its windows over D-Bus, and the tray menu is rebuilt when the list changes.
  - *How it feels:* Capture > Window lists every open app on KDE, not only the Xwayland ones.

- **Audio Editor on Native Shell, with a ringtone finder** (`crates/sharex-audio-editor/`, `crates/sharex-nsh-audio-editor/`, `Tools -> Audio editor`, "Edit audio" in the main window and History; replaces Canary's one-sound trimmer):
  - *What changed:* Brings over ShareX-GPUI's Audio editor. The engine is shared code and the window is rebuilt with NSH; what it shares with the Video editor (transport, ruler, panel controls, dialogs) is `crates/sharex-nsh-media-ui/`. Only Canary has **Find ringtone**: it looks for the part that repeats best, puts both ends at quiet places, offers up to three parts, plays them as a loop and saves an iPhone ringtone (M4R) of at most 30 or 40 seconds. `sharex ringtone <file>` does the same without a window. Recordings need a microphone or system sound as in the screen recorder.
  - *How it feels:* Tracks, clips, effects, recording and export work as in `ShareX-GPUI`. A song becomes a ringtone in a few clicks, and it says plainly when no clean loop was found.

- **Build details in About** (`crates/sharex-nsh-app/src/about_details.rs`, `components.rs`, `build.rs`):
  - *What changed:* About lists the NSH build, the main libraries (with the FFmpeg and ONNX Runtime versions actually loaded), this system, and every crate built into this binary for this platform, generated at build time. **Copy details** copies a plain-text summary with no user, host or folder names.
  - *How it feels:* One click gives everything a bug report needs.

- **Share logs diagnostics submission** (`crates/sharex-core/src/diagnostics/`, `crates/sharex-nsh-app/src/share_logs.rs`, `services/diagnostics/`, `Debug -> Share logs...` and `Debug log -> Share logs...`):
  - *What changed:* Adopts XerahS's opt-in **Share logs** workflow on a dedicated ShareX-Canary Neon Postgres + Neon Function backend (`SHAREX_DIAGNOSTICS_URL` override supported). Scrubs user/computer names, emails, IPv4 addresses, uploaded URL paths, and secrets/tokens locally; lets you choose Past 24 hours or Past week, add an optional note, inspect or save a JSON copy of the exact payload, submit gzip-compressed JSON with server-side deduplication, copy the report ID, or delete the last submitted report. Keeps the existing **Upload log...** button for uploading to your own text destination. Its requests use the proxy from the settings.
  - *How it feels:* Submitting clean crash and debug logs to the ShareX developers takes two clicks, with full transparency into every line sent and one-click report deletion.

## Native Shell Fork Enhancements (`ShareX/nsh`)

`ShareX-Canary` pins our `ShareX/nsh` fork (`fork/v0.10.1`, documented in `ShareX/nsh` `PATCHES.md`) to add desktop support upstream NSH does not yet ship:

| # | Area | Plain-English Summary | Canary Pin Status |
|---|---|---|---|
| 1 | Wayland overlays | Uses `zwlr_layer_shell_v1` so full-screen capture overlays appear above bars and docks with exclusive keyboard input. | Shipped (`0def37401`) |
| 2 | Print Screen key | Adds `Key::PrintScreen` support for global hotkeys across platforms (merged upstream in `v0.10.1`). | Shipped (upstream `v0.10.1`) |
| 3 | Hyprland hotkeys | Bridges global shortcuts over Hyprland's IPC socket so portal-bound hotkeys fire reliably on Hyprland. | Shipped (`0def37401`) |
| 4 | Region magnifier | Lets canvases composite in-memory RGBA image buffers directly so the region magnifier draws without file round-trips. | Shipped (`0def37401`) |
| 5 | Build compatibility | Resolves the `wasm-bindgen` version conflict with `russh-sftp` in the Canary workspace. | Shipped (`0def37401`) |
| 6 | X11 always-on-top | Implements `WindowLevel::Floating` on X11 via runtime `libX11.so.6` EWMH `_NET_WM_STATE_ABOVE` (no-op on Wayland). | Shipped (`0def37401`) |
| 7 | Hyprland tray focus | Falls back to Hyprland IPC focus when tray menu clicks lack an XDG activation token, with guards for covers and new windows. | Shipped (`ad2220ab0`) |

## Recent `ShareX-GPUI` Changes Not Yet Synced to Canary

This table makes it easy to spot recent `ShareX-GPUI` improvements we may want to pull across into Canary:

| Change | Source in `ShareX-GPUI` | What It Covers |
|---|---|---|
| `v0.4.1` release & manifest seq offset | `9e5138ad8`, `060149f13` | Bumps release version to `v0.4.1` and offsets update manifest sequence numbers above `ShareX-Canary` `v0.4.0`. |
| Photo Editor gradient dithering | PR #49 (`f8a5f0f1f`) | Adds 8x8 ordered dithering for gradients when Dither is enabled so long, low-contrast gradients avoid banding. |
| `fix/audit-sweep` bugfix batch | PR #48 (`da348d9c0`) | Translates Image Editor window title and OCR/record/backup/integration errors, preserves repeated response headers, stops stalled `parec` audio capture, treats macOS `ping` exit status 2 as no reply, caches spotlight blur per strength, and avoids copying already-sized frames in Animated GIF Maker. |

## How We Keep This Guide Updated

- **When opening a Canary-exclusive feature PR:** Add a short entry under **In Review (Open PRs)** explaining what changed and how it feels to use, and update `Last updated`.
- **When that PR merges to `develop`:** Move its entry from **In Review (Open PRs)** to **Shipped on `develop`**, note the merge commit or PR status, and update **At a Glance** if it changes a top-level area.
- **When a feature graduates to `ShareX-GPUI` (or a `ShareX-GPUI` fix is synced into Canary):** Retire that entry from the lists in the same PR so this guide always reflects the live differences.

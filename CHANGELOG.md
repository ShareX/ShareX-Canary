# Changelog

All notable user-facing changes to ShareX Canary are documented here. Each release section is embedded directly into its GitHub Release description alongside the SHA-256 checksums.

## [ShareX 0.8.0](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.8.0) - 2026-12-30

### Before you update a portable build

- Portable builds no longer read settings from `%LOCALAPPDATA%\sharex-canary`, so a portable copy updated from 0.7.0 or earlier starts with default settings and an empty history. Your old data is not deleted. To bring it over:
    1. Exit ShareX Canary, including its tray icon.
    2. Create a folder named `ShareX` beside the portable ShareX launcher. If the new version already created one, rename it as a backup and create an empty one.
    3. Copy everything inside `%LOCALAPPDATA%\sharex-canary` into that `ShareX` folder. Copy, do not move, so the original stays as a backup.
    4. Start ShareX Canary.

### Highlights

- **Image effects browser:** Added "Browse effects..." to find, preview and load effects from getsharex.com, and "Import..." to load `.sxie` image effect packages.
- **Share logs:** Added "Share logs..." to send recent logs to the ShareX team. You can review the report or save a copy first. Logs are uploaded only when you press Send.
- Portable builds (with a `Portable` file beside the executable/launcher or `-portable`/`-p`) now keep settings, history, screenshots, and user extensions in their own `ShareX/` folder instead of sharing `%LOCALAPPDATA%\sharex-canary` with installed copies.
- The update dialog now explains why automatic update staging failed and includes a **Retry** button, while skipping artifact downloads when slot preconditions fail.
- Fixed drawings made in the region capture overlay being lost when the capture is confirmed.
- Fixed ellipse and freehand regions being shown and saved as rectangles: the outline and the image now follow the shape, transparent outside it.
- Fixed multi region capture keeping only the last region: the image now holds every selected region, transparent between them, and repeating the last region does the same.
- Fixed the drawing tool options (color, thickness and style) not appearing in region capture.
- Fixed these settings having no effect:
    - "Clipboard content format" and "Open URL format". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - "Notification content format". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - "Force HTTPS for result URLs". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - "Automatic URL shortening length". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - "Copy URL before upload". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - "Automatically clear clipboard". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - "Automatically close after-upload window". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - "Browser path". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - URL regex replacement for result links. <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - The history save settings. <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
    - "Use name pattern for file uploads". <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
- Fixed video thumbnails being saved outside the screenshots folder. <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
- Uploading from a URL no longer has a 10 MiB limit. <a class="badge" href="https://github.com/neonmaus"><i class="fa-brands fa-github"></i>neonmaus</a>
- <kbd>Enter</kbd> and <kbd>Esc</kbd> now confirm and cancel the clipboard upload window. <a class="badge" href="https://github.com/neonmaus"><i class="fa-brands fa-github"></i>neonmaus</a>

### Known limitations

- The Windows files are not code signed, so Windows SmartScreen may show a warning.
- Window capture may not work on the Niri compositor on Linux.

## [ShareX 0.7.0](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.7.0) - 2026-12-27

### Highlights

- **Build details in About:** About now shows what ShareX Canary is built with (NSH, FFmpeg, ONNX Runtime and more), this system, and every component with a filter. **Copy details** puts the summary on the clipboard for a bug report.
- **`sharexcli` for scripts and agents:** A new command line program uploads files, text or piped input and manages destinations and routes, with JSON output and stable exit codes. See [docs/SHAREXCLI.md](docs/SHAREXCLI.md).
- **KovaForge Docs destination:** Upload files, images and text to KovaForge Docs with an upload token.
- **Extension destinations from the command line:** `sharex instance add` now accepts extension destinations such as `ext:com.getsharex.dest.uguu`.
- If you installed ShareX Canary from a Linux `.tar.gz`, reinstall manually once to make `sharexcli` available in your terminal.
- Added "Use OmaSnap for region capture" on Linux when OmaSnap is available (Task settings -> Capture).
- Improved support for <kbd>Print Screen</kbd>, <kbd>Pause</kbd> and <kbd>Scroll Lock</kbd> hotkeys on Windows. Hotkey settings now explain why a shortcut could not be registered.
- Changed the main window to open centered at 1280 × 820. <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
- Fixed left-clicking the tray icon so it runs the configured action. The default is region capture. <a class="badge" href="https://github.com/n3vzery"><i class="fa-brands fa-github"></i>n3vzery</a>
- Fixed middle-click and left double-click actions on the Windows tray icon. If you set a double-click action, a single click waits for the Windows double-click interval. Linux supports middle-click where the desktop panel reports it. Tray behaviour on macOS is unchanged.
- Fixed a Windows issue where <kbd>Esc</kbd> did not cancel a region capture started from the tray icon.
- Added "Copy" and <kbd>Ctrl+C</kbd> to region capture. Copy a selection with its annotations without closing the overlay or running after-capture tasks.
- Changed download names to start with `ShareX-Canary-` so they are easier to distinguish from other ShareX builds.

### Known limitations

- Confirming a region capture discards drawings made in the overlay. Use **Copy** or <kbd>Ctrl+C</kbd> to keep the drawings in the copied image.
- Ellipse and freehand regions appear and are saved as rectangles.
- Windows may refuse <kbd>Print Screen</kbd> or <kbd>Alt+Print Screen</kbd> when another application already owns the shortcut.
- The Windows portable build shares settings with other Canary installations in `%LOCALAPPDATA%\sharex-canary`.

## [ShareX 0.6.1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.6.1) - 2026-12-25

### Highlights

- **Native Wayland windows on KDE Plasma:** The Capture > Window menu, active window capture, and Region Capture's window selection now list all native Wayland windows on KDE Plasma (not only Xwayland windows), and the tray menu's window list stays up to date.
- **Clipboard URL upload settings:** Clipboard upload now honors the task's clipboard URL settings (download and upload URL contents, shorten URL, or share URL) instead of uploading copied URLs as plain text.
- **Concise manual upload errors:** Failed manual uploads now display the concise one-line error reason in the status bar instead of raw multi-line HTTP headers.

## [ShareX 0.6.0](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.6.0) - 2026-12-25

### Highlights

- **Video Editor on Native Shell:** Added the full multitrack Video Editor (`Tools -> Video editor`, hotkey, and History) with tracks, transitions, text overlays, click zooms, audio mixing, and bundled FFmpeg libraries.
- **Multitrack Audio Editor & Ringtone Finder:** Added the multitrack Audio Editor (`Tools -> Audio editor`) with waveforms, microphone/system audio recording, non-destructive live-preview effects (speed, pitch, noise reduction), automatic best-repeating-section iPhone ringtone finder (M4R/M4A export), and the `sharex ringtone` CLI command.
- **NSH 0.11 Destination Extensions:** Upgraded to Native Shell 0.11 and added a headless Destination Extension host (`nsh/extensions`) with native streaming HTTP uploads, a v1.0 TypeScript extension API, bundled Uguu and Hastebin reference destination extensions, and automatic discovery of user extensions in `extensions/destinations`.
- **Chrome-style background auto-updater:** ShareX Canary now checks for updates silently 15 seconds after startup and every 5 hours, stages updates in the background across Windows, macOS, and Linux, surfaces a one-click **Restart to Update...** pill in the main window header bar and system tray menu, and explains GitHub rate limits with a **Retry** action.
- **Side-by-side install & "ShareX Canary" app identity:** The Windows installer now installs ShareX Canary side-by-side with existing ShareX installations without overwriting them, uses consistent OS-prefixed release asset names, and displays **ShareX Canary** in Windows Start Menu search, Taskbar, and OS app launchers across Windows, Linux, and macOS.
- **Upload workflow, toasts & icon:** Listed **My destinations** in the After Capture and Before Upload windows, added copy-file-path support on toast notifications, updated the ShareX Canary glass app icon, eliminated PowerShell/console flashes on Windows startup and capture, and fixed Image Editor clipboard copy persistence.

## [ShareX 0.5.1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.5.1) - 2026-12-22

### Highlights

- **Native Shell (NSH) transition:** First ShareX Canary release built on Native Shell (NSH) across Windows, macOS, and Linux with unified History, GPU-backed Image Editor, screen recording, and A/B slot self-updating.
- **Region capture & file naming:** Added a high-contrast intersection reticle matching the theme accent color, single-click window snapping across all windows, and default timestamp file naming patterns.
- **Settings & navigation:** Consolidated Default task settings under Application settings (expanded by default) and simplified the sidebar and tray navigation.
- **Windows release signing & fixes:** Wired dedicated ShareX Canary Windows signing credentials, fixed the transparent app icon, kept async uploads alive across overlay closes, and improved clipboard persistence.

## [ShareX 0.4.1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.4.1) - 2026-12-20

### Highlights since v0.4.0

- **Final GPUI release on ShareX-Canary:** Bridging release pointing ShareX GPUI installs to `ShareX/ShareX-GPUI` for future GPUI updates while `ShareX/ShareX-Canary` transitions to Native Shell (NSH).
- **Updater simplification:** Removed Ed25519 manifest signatures in favor of OS code signing verification on Windows/macOS and package managers on Linux; the updater asks before downloading updates.
- **Photo Editor & Image Editor:** Added gradient dithering in the Photo Editor, improved preview/thumbnail and image-effect decoding performance, fixed Quick Mask and locked-guide edge cases, and completed localization across editor dialogs and tooltips.
- **Recording, History & Uploaders:** Fixed FFmpeg `ddagrab` monitor targeting, stalled `parec` audio capture, overwrite handling, History date filtering, OneDrive upload range formatting, Plik filename encoding, and custom uploader Export All collisions.

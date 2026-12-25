# Changelog

All notable user-facing changes to ShareX Canary are documented here. Each release section is embedded directly into its GitHub Release description alongside the SHA-256 checksums.

## [ShareX 0.6.1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.6.1) - 2026-12-25 {#v0.6.1}

### Highlights

- **Native Wayland windows on KDE Plasma:** The Capture > Window menu, active window capture, and Region Capture's window selection now list all native Wayland windows on KDE Plasma (not only Xwayland windows), and the tray menu's window list stays up to date.
- **Clipboard URL upload settings:** Clipboard upload now honors the task's clipboard URL settings (download and upload URL contents, shorten URL, or share URL) instead of uploading copied URLs as plain text.
- **Concise manual upload errors:** Failed manual uploads now display the concise one-line error reason in the status bar instead of raw multi-line HTTP headers.

## [ShareX 0.6.0](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.6.0) - 2026-12-25 {#v0.6.0}

### Highlights

- **Video Editor on Native Shell:** Added the full multitrack Video Editor (`Tools -> Video editor`, hotkey, and History) with tracks, transitions, text overlays, click zooms, audio mixing, and bundled FFmpeg libraries.
- **Multitrack Audio Editor & Ringtone Finder:** Added the multitrack Audio Editor (`Tools -> Audio editor`) with waveforms, microphone/system audio recording, non-destructive live-preview effects (speed, pitch, noise reduction), automatic best-repeating-section iPhone ringtone finder (M4R/M4A export), and the `sharex ringtone` CLI command.
- **NSH 0.11 Destination Extensions:** Upgraded to Native Shell 0.11 and added a headless Destination Extension host (`nsh/extensions`) with native streaming HTTP uploads, a v1.0 TypeScript extension API, bundled Uguu and Hastebin reference destination extensions, and automatic discovery of user extensions in `extensions/destinations`.
- **Chrome-style background auto-updater:** ShareX Canary now checks for updates silently 15 seconds after startup and every 5 hours, stages updates in the background across Windows, macOS, and Linux, surfaces a one-click **Restart to Update...** pill in the main window header bar and system tray menu, and explains GitHub rate limits with a **Retry** action.
- **Side-by-side install & "ShareX Canary" app identity:** The Windows installer now installs ShareX Canary side-by-side with existing ShareX installations without overwriting them, uses consistent OS-prefixed release asset names, and displays **ShareX Canary** in Windows Start Menu search, Taskbar, and OS app launchers across Windows, Linux, and macOS.
- **Upload workflow, toasts & icon:** Listed **My destinations** in the After Capture and Before Upload windows, added copy-file-path support on toast notifications, updated the ShareX Canary glass app icon, eliminated PowerShell/console flashes on Windows startup and capture, and fixed Image Editor clipboard copy persistence.

## [ShareX 0.5.1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.5.1) - 2026-12-22 {#v0.5.1}

### Highlights

- **Native Shell (NSH) transition:** First ShareX Canary release built on Native Shell (NSH) across Windows, macOS, and Linux with unified History, GPU-backed Image Editor, screen recording, and A/B slot self-updating.
- **Region capture & file naming:** Added a high-contrast intersection reticle matching the theme accent color, single-click window snapping across all windows, and default timestamp file naming patterns.
- **Settings & navigation:** Consolidated Default task settings under Application settings (expanded by default) and simplified the sidebar and tray navigation.
- **Windows release signing & fixes:** Wired dedicated ShareX Canary Windows signing credentials, fixed the transparent app icon, kept async uploads alive across overlay closes, and improved clipboard persistence.

## [ShareX 0.4.1](https://github.com/ShareX/ShareX-Canary/releases/tag/v0.4.1) - 2026-12-20 {#v0.4.1}

### Highlights since v0.4.0

- **Final GPUI release on ShareX-Canary:** Bridging release pointing ShareX GPUI installs to `ShareX/ShareX-GPUI` for future GPUI updates while `ShareX/ShareX-Canary` transitions to Native Shell (NSH).
- **Updater simplification:** Removed Ed25519 manifest signatures in favor of OS code signing verification on Windows/macOS and package managers on Linux; the updater asks before downloading updates.
- **Photo Editor & Image Editor:** Added gradient dithering in the Photo Editor, improved preview/thumbnail and image-effect decoding performance, fixed Quick Mask and locked-guide edge cases, and completed localization across editor dialogs and tooltips.
- **Recording, History & Uploaders:** Fixed FFmpeg `ddagrab` monitor targeting, stalled `parec` audio capture, overwrite handling, History date filtering, OneDrive upload range formatting, Plik filename encoding, and custom uploader Export All collisions.

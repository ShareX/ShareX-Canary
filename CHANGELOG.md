# Changelog

All notable user-facing changes to ShareX Canary are documented here. Each release section is embedded directly into its GitHub Release description alongside the SHA-256 checksums.

## Unreleased

### Highlights

- **Chrome-style background auto-updater:** ShareX Canary now checks for updates silently 15 seconds after startup and every 5 hours, stages updates in the background across Windows, macOS, and Linux, and surfaces a one-click **Restart to Update...** pill in the main window header bar and system tray menu.
- **Windows side-by-side installation:** The Windows installer now installs ShareX Canary alongside existing ShareX installations without overwriting them, and uses consistent OS-prefixed release asset names.
- **No console window flashes on Windows:** Startup checks, Windows integration settings, and capture/task notification sounds now run natively without flashing a PowerShell or console window.
- **Native Wayland windows on KDE Plasma:** The Capture > Window menu, active window capture and Region Capture's window selection now see every window, not only the Xwayland ones, and the tray menu's window list stays up to date.
- **Image Editor clipboard copy fix:** Copying an image from the Image Editor now uses the persistent clipboard handle so copied images remain available reliably.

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

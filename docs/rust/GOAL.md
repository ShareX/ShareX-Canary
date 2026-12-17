# The goal

Set by Michael on 20 Nov 2026, from Jaex's implementation brief of 19 Nov (the brief itself is not stored in any repo).
CubityFirst and Jaex still to confirm. It is the one statement of what "finished" means; the specs in
`ShareX/sharex-planning` say how we get there, and [FEATURES.md](FEATURES.md) tracks how far we are.

## What we are building

ShareX rebuilt from scratch in Rust, with GPUI and GPUI Kit as the UI foundation, replacing the C# and Avalonia
implementation. It is the real port, not a prototype. When it is finished it does not need the C# code at runtime.

It must be:

1. **Feature complete.** Everything the C# Avalonia ShareX does: capture, image editor, screen recording, workflows,
   uploads and sharing, settings, history, hotkeys, tray, notifications, tools. We do not drop a feature because it is
   hard. A feature that cannot be matched on one platform says so in writing and gets the closest reliable equivalent.
2. **Visually identical.** The UI matches the Avalonia ShareX 1:1: layout, sizes, spacing, type, colours, icons, states,
   animations, light and dark themes, window resizing. It is judged by comparing screenshots at the same size and
   scaling, not by opinion. A screen is not done because it has the same controls.
3. **Cross-platform from the first commit.** Windows, Linux (X11 and every major Wayland compositor) and macOS, with the
   same look on each. Platform code sits behind small interfaces in `src/sys/`. A platform is not claimed until it has
   been built, run and tested on it.
4. **Native Rust.** A clean architecture of our own, not a line-by-line translation of the C# code. The C# app is the
   reference for behaviour and appearance, not for structure.
5. **Fast and reliable.** Quick start, low idle memory, responsive input, smooth drawing, good behaviour with large
   images and several monitors at different scales. Performance is measured, never assumed.

## The rules this implies

- **Study the original first.** Read its source and assets and run it, then build. Do not invent a new UI or simplify a
  feature. The like-for-like release comes before any redesign (R006).
- **Honest status.** No placeholder or fake feature counted as done. Incomplete features, known bugs and platform limits
  are written down. Parity status is recorded per feature in [FEATURES.md](FEATURES.md).
- **Share the drawing code.** The Image Editor's tools, interaction, canvas and rendering are reusable by Region
  Capture, so one implementation serves both. Pointer coordinates, per-monitor scale and high DPI are first-class.
- **Never block the UI thread.** Heavy work runs in the background.
- **Evidence-based choices.** Check what GPUI Kit actually supports on each platform before relying on it. If a
  framework or platform limit blocks a requirement, say so early and propose a sound option instead of building on a
  shaky foundation. Add a dependency only for a clear technical reason, and record why.
- **Always buildable.** Build for all three platforms in CI, test as you go, commit coherent steps, and update the
  checklist and docs with each one.

## Where this is recorded

| Need | Where |
|---|---|
| Parity checklist and tasks | [FEATURES.md](FEATURES.md) (status per feature and platform) |
| Who is doing what | [STATUS.md](STATUS.md) |
| Architecture, platforms, dependencies | [ARCHITECTURE.md](ARCHITECTURE.md), [PLATFORMS.md](PLATFORMS.md), [DEPENDENCIES.md](DEPENDENCIES.md) |
| Decisions and their reasons (what a decision record is for) | `sharex-planning`: `decisions/README.md` and the R-specs |
| How we work together | [AGENTS.md](../../AGENTS.md) |

## Not yet matched to the planning specs

R006 (UX direction), R007 (one editor core with modes instead of three editors) and R008 (destination instances and
routes) describe designs that go beyond the Avalonia app. Under this goal they come after the like-for-like release, or
need the team to say how far they may change the first one.

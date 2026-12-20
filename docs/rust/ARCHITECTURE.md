# Architecture

ShareX in Rust is a Cargo workspace (`crates/`). The C# + Avalonia sources stay in the repository as the reference
for behavior and appearance until the port replaces them.

## Crates

| Crate | Role | Depends on UI? |
| --- | --- | --- |
| `sharex` | The application binary: startup, command line, wiring of the features. | yes |
| `sharex-app` | The ShareX application: main window, tray icon, hotkeys, the capture and upload tasks, and every other window. | yes |
| `sharex-core` | Application logic without UI: settings compatible with ShareX's JSON files, enums, paths, file naming and the task pipeline. | no |
| `sharex-history` | The task history: the `History.db` SQLite database shared with ShareX, its filter and statistics. | no |
| `sharex-history-ui` | The History, Image history and Stats windows. | yes |
| `sharex-uploaders` | Custom uploaders, the built-in image, text and file uploaders, URL shorteners and sharing services. | no |
| `sharex-tools` | The logic of ShareX's tools (hash checker, image splitter, image resizer, video trimmer and more), without any window. | no |
| `sharex-record` | Screen recording: the recorder trait, media clock, audio mixer, adaptive GIF encoder, FFmpeg runner and the native backends per platform. | no |
| `sharex-media` | Video playback for the video tools: the player and the trimmer's preview, without any window. | no |
| `sharex-ocr` | Offline OCR with the PaddleOCR PP-OCRv6 ONNX models (`ShareX.OCR`). | no |
| `sharex-onnx` | The one ONNX Runtime environment the model runners (OCR, Background remover) share. | no |
| `sharex-background-remover` | The Background remover's model runner: an ONNX matting model on the GPU or the CPU. | no |
| `sharex-image-effects` | Applies ShareX's image effect presets (`ShareX.ImageEffectsLib`) to an image. | no |
| `sharex-ipc` | Single-instance transport (Unix socket on Linux/macOS, named pipe on Windows) and trigger IPC protocol shared by `sharex` and `sharex-trigger`. | no |
| `sharex-trigger` | Minimal trigger binary (`sharex-trigger`) for compositor hotkey bindings (`HK-04`): forwards capture jobs, tasks, or files to a running `sharex` instance via `sharex-ipc` without loading GPUI or UI crates. | no |
| `sharex-native-messaging-host` | The second binary, `sharex-native-messaging-host` (`ShareX.NativeMessagingHost`): the browser starts it for each message from the ShareX extension; it echoes the message back, saves it to a temp file and starts `sharex -NativeMessagingInput <file>`. Ships beside `sharex` with the browser manifests its build copies there. | no |
| `sharex-updater` | The updater's core: the release manifest, safe extraction of a payload into a slot, and the A/B slot state machine. Platform trust comes from OS code signing (Authenticode on Windows, Developer ID + notarization on macOS); Linux installs notify only. Built into the launcher too. | no |
| `sharex-launcher` | The `sharex-launcher` binary: the small, stable program the user starts, which picks the good slot, checks its program's hash and starts it, and falls back when a new version fails twice. | no |
| `sharex-theme` | Theme tokens: the ShareX Dark/Light palettes, fonts, density (`ShareXTheme.axaml`, `ControlStyles.axaml`). | no |
| `sharex-icons` | The Modern and Legacy SVG icon packs embedded at build time, key constants generated from `AppIcons.cs`, rasterization with resvg. | no |
| `sharex-l10n` | UI strings in YAML files, `locales/<catalog>/<lang>.yml` (converted from the original RESX catalogs, so every ShareX language, plus the strings that exist only in the Rust app), packed into static tables and typed keys at build time. | no |
| `sharex-session` | What system this is (session type, compositor, sandbox, distribution) and the ordered backends per platform feature; `sharex --diagnose`. No I/O except `Environment::from_process`. | no |
| `sharex-annotate` | The annotation model, geometry, hit testing, tool options (`ImageEditorOptions` JSON) and the editing session (`Editor`: tools, selection, pointer interactions, undo). | no |
| `sharex-render` | CPU rendering of annotations and effects with tiny-skia; text with cosmic-text. Used for the screen and for export. | no |
| `sharex-imaging` | Image loading/saving and pixel operations. | no |
| `sharex-capture` | Monitors, virtual screen capture, window detection. | no |
| `sharex-ui` | GPUI building blocks styled like the Avalonia controls: theme global, icons, buttons, dropdowns, menus, tooltips. | yes |
| `sharex-editor` | The Image Editor view and window, and the annotation toolbar shared with Region Capture. | yes |
| `sharex-region` | Region Capture. | yes |
| `sharex-photo-editor` | The Photo editor's core (`ShareX.PhotoEditor/Core`, PE-01): the document, every layer kind with layer styles, vector paths, blend modes, the compositor, history and the Layer menu's document commands; the Image menu's transforms, the project file and image import and export to come. Plain data and functions, no window; its tests check it against goldens written from the C# core. | no |
| `sharex-photo-editor-ui` | The Photo editor window (`ShareX.PhotoEditor/UI` and `Integration`, PE-02): the title bar and menus, documents and the canvas, the dock and panels, the toolbar and options bar, and dialogs, on `sharex-photo-editor`. `sharex-app` opens it and supplies the ShareX services. | yes |
| `parity` (`benchmarking/parity`) | Visual parity checks: compares two screenshots and reports where they differ, and finds layout shifts (not shipped). | no |

Everything below the UI crates is plain Rust with unit tests and no windowing dependency. The exceptions to "no GPU"
are platform code: `sharex-capture` reads HDR screens back through Direct3D 11 on Windows, and the native recorders and
the ONNX runners may use the GPU.

## Image Editor and Region Capture share one editing core

`sharex_annotate::Editor` holds the document (image + annotations), the active tool, the selection and the
interaction in progress. Views translate pointer positions to image pixels and call `press`, `drag`, `release`,
`press_handle`, and the commands (`undo`, `delete_selected`, ...). Each call returns `Changes` telling the view what
to redraw. The same `Editor` drives the Image Editor canvas and the Region Capture windows, and the toolbar
(`sharex_editor::toolbar`) is generic over a `ToolbarHost` trait implemented by both.

## Rendering

- **Base image**: uploaded once to the GPU as 2048px tiles and drawn by GPUI at the zoom level (fast pan/zoom, no
  texture size limits).
- **Annotations**: rendered on the CPU by `sharex-render` into a layer covering only the visible area at device
  resolution, then drawn as one image. Re-rendered only when annotations, zoom or scroll change. The exporter
  (`Renderer::flatten`) runs the same code at 1:1, so the saved image matches the screen.
- **Effects** (blur, pixelate, highlight, magnify, spotlight) read the source pixels; blurred copies of the image
  and processed regions are cached per setting.
- **Chrome** (toolbars, menus, handles, overlays) is drawn by GPUI elements. Icons are rasterized by resvg at their
  exact device-pixel position, so they are not resampled.

Why a CPU layer for annotations instead of GPU paths: Avalonia renders the original with Skia, and tiny-skia is a
port of Skia's rasterizer. Using it for both screen and export gives Skia-like antialiasing, strokes, dashes and
joins, and makes the editor's view and the exported file identical.

## Region Capture windows

The screen is captured before any window opens and composed into one virtual-screen image (capture pixels).
One borderless, topmost GPUI window opens per monitor; all of them render the same `RegionCapture` entity, which
maps each window to its monitor's slice of the image. Selections and annotations live in image pixels, so they can
span monitors with different scale factors.

## Visual parity

The Avalonia app is the specification. Values come from its XAML/C# (sizes, paddings, colors, fonts, the
geometry each annotation builds), and every screen is checked by screenshotting both apps and diffing them
pixel by pixel (`parity compare`, `parity align`). See [DEVELOPMENT.md](DEVELOPMENT.md).

Text uses the font's natural line spacing (Segoe UI: 1.33) like Avalonia `TextBlock`s, not GPUI's default line
height, so text sits at the same baseline.

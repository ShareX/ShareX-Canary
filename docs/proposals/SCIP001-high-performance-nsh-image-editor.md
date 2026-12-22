# SCIP001: High-Performance Pure-Rust NSH Image Editor Architecture

| Field | Value |
| --- | --- |
| Proposal | SCIP001 |
| Status | Implemented on `develop` (pending multi-platform live GPU smoke check) |
| Date | 2026-12-21 |
| Author | Declan Murphy (for McoreD) |
| Scope | `crates/sharex-nsh-editor` (with compatibility for `crates/sharex-nsh-region` and optional `ShareX/nsh` fork improvements) |
| Reference Codebases | `ShareX/ShareX-GPUI` (`crates/sharex-editor`), `ShareX/ShareX-Lite` (`crates/sharex-nsh/src/editor.rs`), `ShareX/nsh` (`ad2220ab0`), `omacom/omasnap` (`f6af4dd`) |

## 1. Summary

Keep the ShareX-Canary Image Editor 100% pure Rust (no TSX or QuickJS runtime) and replace its zoom-scaled monolithic `canvas()` with a viewport-locked `nsh_gpu::GpuRenderer` (`gpu_view()`) paired with a thin `overlay_ver` vector `canvas()`.

The design combines:

- **From `ShareX-GPUI`:** viewport-relative camera (`zoom`, `scroll`, `dpi_scale`), 4096 px GPU tiling with parallel uninitialized tile prep, 3-layer z-order caching (`below` / `active` / `above`) clipped to tight `layer_device_area` bounds, and translation-only / whole-pixel scroll fast paths.
- **From `ShareX-Lite`:** strict two-tier reactivity (`editor_ver` vs `overlay_ver`), separation of static/GPU layers from the repainting overlay, and synchronous live vector stroke preview on drag with exact `sharex-render` flattening on commit and export.
- **From `ShareX/nsh` (`ad2220ab0`):** native Rust `gpu_view().renderer(...)`, dedicated render-thread `wgpu` presentation, push-based `GpuWaker::wake()` (0% idle CPU), direct premultiplied texture uploads, and WGSL effect shaders.
- **From `omacom/omasnap` (`f6af4dd`):** frame-coalesced pointer-move repaints (16 ms ceiling for 500-1000 Hz mice), strict zero-blocking UI thread for Copy/Save/Open/OCR, fast low-filter PNG export, tight source-patch scoping for lens/effect sampling, bounded Freehand point/smoothing budgets, lazy heavy sub-widget init, and multi-DPI pixel-diff smoke testing.

This proposal also root-causes and fixes the live bug where **Freehand strokes do not appear on screen until mouse-up**.

## 2. Current Bottlenecks in `crates/sharex-nsh-editor`

Canary already ported parts of GPUI's `AnnotationLayers` (`below` / `active` / `above` and bounded `EffectTextures`) into `crates/sharex-nsh-editor/src/annotation_layers.rs`, but four structural bottlenecks keep it far below NSH's performance ceiling:

1. **Monolithic `canvas()` replays the full image on every drag frame:** In `crates/sharex-nsh-editor/src/lib.rs:1604-1697`, `base`, `below`, `gpu`, `active`, `above`, handles, crop shade, and tool regions all paint inside one `canvas()`. Every `canvas_ver` bump produces a new `Arc<Drawing>`, forcing NSH's 2D canvas backend (CPU Cairo on Linux, CoreGraphics on macOS, Direct2D on Windows) to invalidate and replay the entire scaled canvas.
2. **Zoom-inflated layout box:** `editor-canvas` sizes its layout box to `(iw * zoom) x (ih * zoom)` (`crates/sharex-nsh-editor/src/lib.rs:1700-1701`) instead of clamping rendering to the visible viewport. Zooming a 4K screenshot to 300-400% explodes backing-store memory and repaint latency.
3. **CPU pixel-format churn and full-image preview clones:** `pixmap_region_rgba()` (`crates/sharex-nsh-editor/src/annotation_layers.rs:65-86`) allocates a fresh zeroed `Vec<u8>` and demultiplies `tiny-skia` premultiplied pixels into straight RGBA for `ImageSrc::rgba`, which NSH's platform backends then re-premultiply and copy onto a platform surface. When `background_open || effect_panel.is_some()` (`crates/sharex-nsh-editor/src/lib.rs:1626-1631`), slider moves fall back to cloning and uploading a full-image CPU composite (`rendered`).
4. **Polling timer instead of push wake:** Background effect textures are collected via a 16 ms `set_timeout` polling loop (`crates/sharex-nsh-editor/src/lib.rs:533-579`) rather than push notifications.
5. **Synchronous UI-thread export, disk I/O, and slow default PNG encoding:** `copy_image` (`crates/sharex-nsh-editor/src/lib.rs:888-920`), `save_image` (`crates/sharex-nsh-editor/src/lib.rs:922-1030`), and `open_image_file` (`crates/sharex-nsh-editor/src/lib.rs:1032-1046`) run `st.flatten()`, `arboard::Clipboard::set_image`, `img.save()`, and `sharex_imaging::load_image()` synchronously on the UI thread (including inside `spawn(async move)` on NSH's UI executor). Direct `img.save()` also uses the `image` crate's slow default zlib/adaptive-filter PNG encoder instead of a fast screenshot-oriented path.

## 3. Bug Analysis: Freehand Stroke Does Not Draw Until Mouse-Up

### 3.1 Primary Root Cause (Verified Across Linux, Windows, and macOS)

The bug is a starvation race between per-move `ImageSrc::rgba` URI generation in `sharex-nsh-editor` and asynchronous bitmap loading in NSH's `canvas::set`.

```mermaid
sequenceDiagram
  participant User as Pointer Move (60-120 Hz)
  participant Ed as sharex-nsh-editor
  participant Canvas as NSH canvas::set
  participant Pool as NSH Async Image Loader

  User->>Ed: on_mouse_move (point N)
  Ed->>Ed: editor.drag() + tiny-skia raster -> ImageSrc::rgba (URI "rgba://101")
  Ed->>Canvas: new Arc<Drawing> referencing "rgba://101"
  Canvas->>Canvas: images.retain(...) evicts "rgba://100"
  Canvas->>Canvas: images.insert("rgba://101", None)
  Canvas->>Pool: async load_bitmap_data("rgba://101")
  Canvas-->>User: view.changed() paints None -> STROKE INVISIBLE

  User->>Ed: on_mouse_move 8ms later (point N+1)
  Ed->>Canvas: new Arc<Drawing> referencing "rgba://102"
  Canvas->>Canvas: images.retain(...) EVICTS "rgba://101" BEFORE LOAD FINISHES
  Canvas->>Canvas: images.insert("rgba://102", None)
  Pool-->>Canvas: "rgba://101" finished -> images.get_mut("rgba://101") is None -> DROPPED

  User->>Ed: on_mouse_up
  Ed->>Canvas: committed below layer ("rgba://199"), no further URI churn
  Pool-->>Canvas: "rgba://199" finishes -> slot = Some(bitmap) -> STROKE POPS IN
```

Exact code chain:

1. Each `on_mouse_move` (`crates/sharex-nsh-editor/src/lib.rs:2303-2315`) calls `st.editor.drag(pt, mods)` (appending to `Kind::Freehand { points, .. }`) and then `repaint_canvas()` -> `st.update_layers()`.
2. `AnnotationLayers::update()` (`crates/sharex-nsh-editor/src/annotation_layers.rs:860`) re-rasterizes the growing stroke and wraps it in `ImageSrc::rgba(...)`.
3. `ImageSrc::rgba` (`ShareX/nsh` `crates/nsh-core/src/element/asset.rs:211-218`) mints a brand-new unique URI (`crate::image::rgba_key()`) on every call.
4. `canvas::set` on all three desktop backends (`nsh-platform-linux/src/canvas.rs:333-387`, `nsh-platform-windows/src/canvas.rs:258-266`, `nsh-platform-macos/src/canvas.rs:227-252` & `420`) runs `c.images.retain(...)` (immediately evicting the previous active frame), inserts `None` for the new URI, dispatches an async `load_bitmap_data` / `load_data` fetch onto `images().load(...)` (`nsh-platform-linux/src/image.rs:419-460`), and calls `view.changed()`.
5. While the user drags continuously with Freehand, each move arrives before the prior async load posts back to the main thread, so `c.images.retain(...)` evicts the pending entry and its completion callback finds `images.get_mut(&key) == None` and silently discards the bitmap.
6. The active stroke therefore paints blank for the entire gesture and only pops into view after `on_mouse_up` stops emitting new URIs and the committed `below` layer finishes loading.

Why Freehand is hit hardest: unlike a Rectangle or Arrow where pausing the cursor briefly lets one `rgba://N` finish loading, Freehand is dragged in one continuous motion from press to release, causing uninterrupted async-loader starvation.

### 3.2 Secondary Input Hazards to Address Alongside the Fix

- **Linux pen/tablet/touch motion skip:** `nsh-platform-linux/src/input.rs:939-949` skips `mouse_moved(...)` whenever `event.device_tool().is_some()` or the GDK device source is `Pen`, `Touchscreen`, or `TabletPad`. Freehand drawing with a stylus or touchscreen on Linux will receive no `on_mouse_move` events unless NSH routes pen/pointer motion through `on_mouse_move` (or the editor also binds pointer/pen drag events).
- **Strict button mask drop:** `crates/sharex-nsh-editor/src/lib.rs:2265` immediately commits the drag (`finish_active_drag(None, mods)`) if any move event arrives with `e.pressed_button != Some(MouseButton::Left)`. Verify on Wayland/X11/macOS/Windows that transient modifier-only moves or stylus moves cannot prematurely terminate an active Freehand stroke.

### 3.3 Three-Layer Fix for the Freehand Bug

1. **Immediate Fix (Phase 1, inside `crates/sharex-nsh-editor`):**
   - Adopt `ShareX-Lite`'s synchronous live vector preview (`crates/sharex-nsh/src/editor.rs:730-810`) on the thin `overlay_ver` `canvas()` for active vector drags, starting with `Kind::Freehand` (using the same quadratic midpoint smoothing as `crates/sharex-render/src/shapes.rs:159-175`, plus straight Shift-segment preview and optional arrowhead) and extending to Rectangle, Ellipse, Line, Arrow, and Highlight.
   - Because `Painter` path ops (`move_to`, `quadratic_curve_to`, `line_to`, `stroke`) execute synchronously inside the current paint frame with zero `ImageSrc::rgba` allocation and zero async fetch, Freehand strokes appear on the very first move frame with sub-frame latency.
   - On `on_mouse_up`, `sharex-render` bakes the final annotation into the cached layer so saved and resting pixels remain bit-for-bit identical to `sharex-render`.
2. **Structural Fix (Phase 2, `gpu_view()`):**
   - For any active annotation that still rasterizes via `tiny-skia` (heavy drop shadows, speech balloons, text editing, rotated complex items), `EditorGpuRenderer::render()` uploads the premultiplied `Arc<[u8]>` synchronously via `wgpu::Queue::write_texture` inside the same frame before issuing the draw call. The previous frame is never evicted into a blank state and NSH's async URI image loader is never on the drag path.
3. **Platform Fix (Optional, `ShareX/nsh` fork patch):**
   - In `nsh-platform-{linux,windows,macos}/src/canvas.rs` (`canvas::set`), when an image carries in-memory `ImageData::Rgba`, construct the platform bitmap synchronously (`gdk::MemoryTexture` -> `Cairo::ImageSurface` on Linux, `CGImage` on macOS, `ID2D1Bitmap` on Windows) instead of round-tripping raw RGBA bytes through the async `images().load()` thread pool.
   - This eliminates the same `draw_image_src(ImageSrc::rgba)` starvation bug for `crates/sharex-nsh-region` and `crates/sharex-nsh-photo-editor` as well.

## 4. Target Pure-Rust Architecture

### 4.1 What We Take From Each Reference Repo

| Architectural Element | Reference Source | Problem Solved in Canary |
| --- | --- | --- |
| **Viewport-relative camera (`zoom`, `scroll`, `dpi_scale`)** | `ShareX-GPUI` (`crates/sharex-editor/src/view.rs:37-58`, `422-475`) | Eliminates `(iw * zoom) x (ih * zoom)` layout sizing; memory and frame cost stay bounded to the visible viewport from 25% to 3200% zoom, with 100% = 1:1 device pixels. |
| **4096 px GPU tiling + parallel uninit tile prep** | `ShareX-GPUI` (`crates/sharex-editor/src/surface.rs:10-157`) | Single texture for 4K captures, safe under GPU texture limits on 8K / multi-monitor captures, zero pre-zeroing overhead via `par_bands` + `MaybeUninit`. |
| **3-layer split (`below` / `active` / `above`) + tight `layer_device_area`** | `ShareX-GPUI` (`annotation_layers.rs:1-21`, `annotation_canvas.rs:71-132`) | Preserves true z-order when editing an older shape and clips CPU rasterization to the visible tight bounding box rather than full image space. |
| **Translation-only & whole-pixel scroll fast paths** | `ShareX-GPUI` (`annotation_layers.rs:13-21`) | Moving a non-effect shape or panning updates a GPU quad offset with zero CPU re-rasterization or shadow re-blur. |
| **Two-tier signal isolation (`editor_ver` vs `overlay_ver`)** | `ShareX-Lite` (`crates/sharex-nsh/src/editor.rs:53-64`) | Keeps 60-120 Hz pointer/wheel/pinch updates completely isolated from toolbars, sidebars, menus, and window title signals. |
| **Synchronous live vector preview on drag, exact `sharex-render` on commit** | `ShareX-Lite` (`crates/sharex-nsh/src/editor.rs:4-9`, `730-810`) | Fixes the Freehand invisible-until-mouseup bug immediately and removes `tiny-skia` + RGBA churn on fast stroke drags. |
| **Pure-Rust `gpu_view()` (`wgpu`) + `GpuWaker`** | `ShareX/nsh` (`crates/nsh-core/src/element/host.rs:738`, `crates/nsh-gpu/src/lib.rs:64-438`) | Dedicated render-thread compositing, direct premultiplied uploads (no demultiply), WGSL live effects, zero-copy presentation on macOS/Windows, and 0% idle CPU. |
| **16 ms pointer-move repaint coalescing** | `omacom/omasnap` (`src/editor.cpp:898-905`) | Keeps 500-1000 Hz gaming mice from flooding `overlay_ver` `canvas()` rebuilds on every raw OS pointer sample. |
| **Zero-blocking UI thread for Copy/Save/Open/OCR** | `omacom/omasnap` (`docs/threading.md:1-82`) | Removes UI stalls on 4K/8K captures by moving `st.flatten()`, PNG encoding, clipboard transfer, and file decode off the UI thread onto a worker thread. |
| **Fast, memory-bounded PNG export** | `omacom/omasnap` (`src/png.cpp:74-168`) | Replaces default slow PNG encoding (`img.save()`) with fast level-1 deflate + `FilterType::NoFilter` (or `fdeflate`/`libdeflater`) in bounded memory for crisp Copy/Save latency. |
| **Tight source-patch scoping for lens/effect sampling** | `omacom/omasnap` (`src/capture.cpp:1156-1168`, `src/editor.cpp:7602-7635`) | Computes exact sampled source bounds (`spotlightSampleBounds`-style) so Magnifier/Spotlight/Blur passes process only the small patch actually read rather than the whole canvas. |
| **Bounded Freehand budgets, lazy init & multi-DPI pixel-diff tests** | `omacom/omasnap` (`src/stroke-smoothing.cpp`, `src/editor.cpp:876-880`, `tests/selection-repaint-smoke.cpp`) | Prevents quadratic hit-test/smoothing stalls on huge scribbles, defers heavy sub-widget setup until first use, and validates live preview vs `sharex-render` across `1.0x`/`1.5x`/`2.0x` DPI. |

### 4.2 Architecture Flow

```mermaid
flowchart TB
  subgraph UI["UI Thread (Pure Rust NSH)"]
    Chrome["Toolbars, Sidebars, Pickers, Dialogs (editor_ver / options_ver only)"]
    Input["Viewport Container (pointer, wheel, pinch, drop, keyboard)"]
    Session["Camera + EditorSession (sharex-annotate)"]
    Overlay["Thin Overlay canvas() (overlay_ver, pointer_events=None: live freehand/vector preview, handles, crop, caret, scrollbars)"]
  end

  subgraph Shared["Lock-Minimized Shared State"]
    Packet["Arc<Mutex<ViewportPacket>> (CameraUniform, TiledBase, PremulLayers, GpuEffectParams, generation counters)"]
    Waker["OnceLock<GpuWaker> (coalesced push wake, animating() = false)"]
  end

  subgraph GPU["NSH Render Thread (EditorGpuRenderer: nsh_gpu::GpuRenderer)"]
    Tiles["4096 px wgpu::Texture Base Tiles (uploaded once per ImageKey)"]
    Layers["Premultiplied below / active / above Textures (sync queue.write_texture)"]
    Pass["Single Viewport Render Pass: Workspace BG -> Checkerboard -> Base -> below -> WGSL Effects / Active -> above"]
    Present["Zero-copy IOSurface (macOS) / D3D12-D2D (Win) / GdkMemoryTexture (Linux)"]
  end

  subgraph BG["Worker Thread"]
    Export["sharex-render Exact Flatten (Copy / Save / Upload)"]
  end

  Input -- "120 Hz drag / pan / zoom (zero chrome signals)" --> Session
  Session -- "update snapshot + wake()" --> Packet
  Session --> Waker
  Waker --> Pass
  Packet --> Tiles
  Packet --> Layers
  Tiles --> Pass
  Layers --> Pass
  Pass --> Present
  Session -- "overlay_ver only when live stroke / handles / crop / scrollbars change" --> Overlay
  Session -- "editor_ver only on commit / undo / redo / tool switch" --> Chrome
  Session -- "async flatten" --> Export
```

## 5. Concrete Module Design (`crates/sharex-nsh-editor`)

### 5.1 `camera.rs` (New)

Ported from `ShareX-GPUI` `view.rs` and `scroll_bars.rs`:

- Owns `zoom`, `scroll: (f32, f32)`, `viewport_pts: (f32, f32)`, `dpi_scale: f32`, and `image_dims: (u32, u32)`.
- `effective_zoom() = zoom / dpi_scale.max(0.01)` so 100% zoom maps 1 image pixel to 1 device pixel at any HiDPI scale.
- Provides `screen_to_image()`, `image_to_screen()`, cursor-anchored wheel/pinch zoom, Space-drag / middle-drag panning, whole-pixel snapping, and virtual scrollbar geometry + hit-testing.
- Replaces the zoomed `editor-canvas` container with a viewport-sized `gpu_view()` filling the workspace (`flex_1().w_full().h_full()`).

### 5.2 `gpu_state.rs` (New)

Lock-minimized shared state between the UI thread and `EditorGpuRenderer`:

- `ViewportPacket` behind `Arc<Mutex<ViewportPacket>>` (lock held only to swap `Arc` handles and copy small uniform structs, never during rasterization or GPU encoding).
- Monotonic generation counters (`base_gen`, `below_gen`, `active_gen`, `above_gen`, `camera_gen`) so `render()` uploads only what changed.
- `waker: Arc<OnceLock<GpuWaker>>`, populated once inside `GpuRenderer::prepare(cx)`.
- `gpu_available: Arc<AtomicBool>`, flipped to `true` in `prepare()`. Headless tests (`nsh-testing`) and software-only environments without a GPU adapter fall back cleanly to the split `image()` + `overlay_ver` `canvas()` path.
- Bypasses `GpuRenderer::set_prop` JSON serialization completely on the 120 Hz hot path by sharing Rust `Arc` state directly between the UI closures and the renderer.

### 5.3 `gpu_viewport.rs` (New)

Implements `nsh_gpu::GpuRenderer` and mounts directly via `nsh_core::element::gpu_view().renderer(move || EditorGpuRenderer::new(shared.clone()))`:

- **Base image tiles:** Uploads 4096 px RGBA tiles once per `ImageKey`. Uses linear filtering when zoomed out and nearest-neighbor when zoomed in (`>= 200%` or pixel-grid mode).
- **Cached annotation layers (`below`, `active`, `above`):** Tight `PixelRect` textures uploaded directly from premultiplied `tiny-skia::Pixmap::data()` (`wgpu::TextureFormat::Rgba8Unorm`, premultiplied alpha blend state). Moving an active shape or panning only updates quad uniforms (zero re-upload).
- **WGSL live effects & panel previews:**
  - Active Blur (separable/Kawase ping-pong pass), Pixelate, Highlight (multiply blend), Magnifier, and Spotlight cutout run directly in shaders over the GPU base tiles.
  - Following `omasnap`'s `spotlightSampleBounds()` pattern, scope ping-pong effect passes and CPU fallback lens composition to the exact clipped source patch read by the active annotation (plus filter radius padding), never the full image or full viewport.
  - Background panel (padding, corner radius, shadow, solid/gradient backdrop) and core Image Effects sliders (brightness, contrast, gamma, hue, saturation, grayscale, blur) preview live on GPU without cloning full-image CPU buffers.
- **Zero idle CPU:** `animating()` returns `false`. Frames encode strictly on `GpuWaker::wake()` or viewport size/scale changes.
- **Format safety:** Pipelines key on `frame.format()` (`Rgba8Unorm` / `Bgra8Unorm`), rebuilding only if the surface format changes, and emit premultiplied sRGB as required by `nsh-gpu`.

### 5.4 `viewport_overlay.rs` (New)

Mounted as a child of `gpu_view()` with `.absolute().inset_0().pointer_events(PointerEvents::None)`:

- Subscribes strictly to `overlay_ver` (never `editor_ver`, `options_ver`, or `layout_ver`).
- **Frame-coalesced pointer repaints (`<= 60-120 Hz`):** High-polling-rate pointer samples still append geometry immediately in `EditorSession`, but `overlay_ver` bumps are coalesced on a single-shot frame timer (`~16 ms` cap, or display-rate paced, matching `omasnap`'s `pointerRepaintTimer_`) and flushed immediately on `on_mouse_up`, so 1000 Hz mice never trigger 1000 `canvas()` rebuilds per second.
- **Bounded Freehand work & lazy heavy chrome:** Cap per-stroke point/simplification budgets (e.g., arc-length resampling / bounded iterative RDP if post-stroke simplification is enabled, and minimum point spacing) so adversarial multi-thousand-point scribbles never cause quadratic hit-test or path-build stalls. Defer heavy sub-widgets (such as rich text-editing inputs or optional side panels) until first use instead of allocating them at window open.
- Draws crisp vector UI chrome in viewport points:
  - Live active Freehand strokes (quadratic midpoint smoothing matching `sharex-render`) and fast live vector previews during drag (with `active` GPU layer suppressed for tools using live vector preview to prevent double-drawing).
  - Selection handles, hover outline, pending crop shade + handles, Clone / Cut Out dashed preview rect, Canvas Size frame, live text-edit caret, and virtual scrollbars.

### 5.5 `annotation_layers.rs` (Evolved In Place)

Preserves full compatibility with `crates/sharex-nsh-region/src/lib.rs`:

- Adds a premultiplied layer representation (`PremulLayer { rect: PixelRect, pixels: Arc<[u8]> }`) produced directly from `tiny-skia::Pixmap` sub-rects without calling `demultiply()`.
- Keeps existing `ImageSrc`-based helpers intact for `sharex-nsh-region` and the no-GPU fallback path.
- Replaces `LayerTarget::for_image(w, h, z)` (`crates/sharex-nsh-editor/src/lib.rs:256-261`) with a viewport-clipped `LayerTarget` built from `Camera`.

### 5.6 Non-Blocking Export, Fast PNG Encoding & Single Source of Truth

- **Zero-blocking UI thread:** Copy, Save, Save As, Pin, Print, Upload, and Open Image (`crates/sharex-nsh-editor/src/lib.rs:888-1046`) snapshot the lightweight document state (`Arc<RgbaImage>` + `Vec<Annotation>` + options) and execute `sharex-render` flattening, image encoding/decoding, clipboard transfer, and atomic file writes on a background OS worker thread (`std::thread::spawn` / worker pool), posting only completion/toast/close updates back to the UI thread. Guard reentrancy with an in-flight export flag so repeated shortcuts cannot stack duplicate flattens.
- **Fast, memory-bounded PNG export:** Replace direct `img.save()` calls (`crates/sharex-nsh-editor/src/lib.rs:970, 1007`) with a fast PNG writer path in `sharex-imaging` using `CompressionType::Fast` + `FilterType::NoFilter` (or `fdeflate` / `libdeflater` level 1 without per-row adaptive prediction, matching `omasnap`'s `src/png.cpp` strategy and keeping working buffers bounded for tall stitched captures).
- **Single source of truth:** Flattened pixels always come from `sharex-render`, keeping exported output bit-for-bit consistent across platforms and independent of live GPU preview approximations.

## 6. Platform Realities (`ShareX/nsh` at `ad2220ab0`)

Canary's root `Cargo.toml` already enables the `shader` feature on `nsh-engine`, `nsh-platform-linux`, `nsh-platform-macos`, and `nsh-platform-windows`. Adding `nsh-gpu` to workspace dependencies requires no NSH version bump.

| Platform | `gpu_view()` Presentation in `ad2220ab0` | Notes |
| --- | --- | --- |
| **macOS** | Zero-copy `IOSurface` sublayer (`nsh-platform-macos/src/gpu_view.rs`) | Native display-link pacing; zero CPU copy on steady frames. |
| **Windows** | Zero-copy shared D3D12/D2D texture + fence (`nsh-platform-windows/src/gpu_view.rs`) | Shares adapter with D3D11 window; automatic bitmap fallback if adapter differs. |
| **Linux (GTK)** | Readback to `GdkMemoryTexture` (`nsh-platform-linux/src/gpu.rs`) | Clamped to viewport size (much faster than zoomed CPU Cairo). Optional Phase 4 fork patch can add zero-copy `gdk::DmabufTextureBuilder` if 4K 120 Hz profiling justifies it. |
| **Headless / Tests** | No GPU adapter -> `prepare()` skipped | `gpu_available == false` cleanly activates the split `image()` + `overlay_ver` fallback so `nsh-testing` suites stay green without a GPU. |

## 7. Phased Implementation Plan

### Phase 0: 15-Minute Multi-Window `gpu_view()` Smoke Check
- Verify mounting, resizing, DPI scaling, and closing a trivial `gpu_view()` inside Canary's detached `app_window()` (`sharex-nsh-editor`) on Linux Wayland/Hyprland, Windows, and macOS before building full shaders.

### Phase 1: Freehand Live-Stroke Fix + Camera + Reactivity Split + Non-Blocking I/O (No Shaders Yet)
- Add `camera.rs` (viewport-clamped pan/zoom/DPI/scrollbars) and remove `(iw * zoom) x (ih * zoom)` sizing.
- Split `overlay_ver` from `editor_ver`, mount the thin `viewport_overlay` `canvas()` (`pointer_events(None)`), and coalesce high-polling-rate pointer repaints on a single-shot frame timer (`<= 16 ms`, flushed on `on_mouse_up`).
- Move live `Kind::Freehand` (and simple vector drag previews) onto synchronous `Painter` path ops in `viewport_overlay`, fixing the invisible-until-mouseup bug immediately, and enforce bounded point/work budgets on long Freehand strokes.
- Audit Linux stylus/touch motion (`nsh-platform-linux/src/input.rs:939-949`) and `pressed_button` drag release guard (`crates/sharex-nsh-editor/src/lib.rs:2265`).
- Move `copy_image`, `save_image`, and `open_image_file` (`crates/sharex-nsh-editor/src/lib.rs:888-1046`) flatten/encode/decode/clipboard work off the UI thread, switch interactive PNG saves from `img.save()` to fast no-filter compression in `sharex-imaging`, and defer heavy unused sub-widget setup until first use.
- Clip `LayerTarget` to visible viewport bounds and add unit + headless regression tests proving Freehand strokes paint on intermediate `on_mouse_move` events before `on_mouse_up`.

### Phase 2: Core `EditorGpuRenderer` (`nsh-gpu`)
- Add `nsh-gpu` to workspace `Cargo.toml` and `crates/sharex-nsh-editor/Cargo.toml`.
- Implement `gpu_state.rs` and `gpu_viewport.rs`: 4096 px tiled base upload, direct premultiplied `below`/`active`/`above` textures (zero demultiply), GPU translation/scroll quad fast path, `GpuWaker` push wake, and headless/no-GPU fallback.
- Benchmark 4K capture pan, 25%-400% zoom, and active annotation drag on Linux, Windows, and macOS.

### Phase 3: WGSL Live Effects & Panel Previews
- Implement WGSL fragment/compute passes for active Blur, Pixelate, Highlight, Magnifier, and Spotlight cutouts over the GPU base tiles, scoped tightly to each annotation's sampled source patch (`spotlightSampleBounds`-style) plus filter padding.
- Move live Background panel and core Image Effects slider previews to GPU uniforms/shaders.
- Delete the 16 ms `set_timeout` effect poller (`crates/sharex-nsh-editor/src/lib.rs:533-579`) and CPU `render_src` slider clones.
- Add a multi-DPI (`1.0x`, `1.5x`, `2.0x`) pixel-diff smoke test (modeled on `omasnap`'s `selection-repaint-smoke.cpp`) verifying live preview / partial redraw consistency against full-frame `sharex-render` output.

### Phase 4: Optional Platform & Reuse Enhancements (Data-Driven)
- **NSH fork (`canvas::set` sync `ImageData::Rgba`):** Materialize in-memory `ImageData::Rgba` synchronously in `nsh-platform-{linux,windows,macos}/src/canvas.rs` so `sharex-nsh-region` and other canvas callers never hit async-loader starvation either.
- **Linux DMA-BUF zero-copy:** Add `gdk::DmabufTextureBuilder` presentation in `nsh-platform-linux/src/gpu.rs` only if Phase 2/3 profiling on 4K 120 Hz shows `GdkMemoryTexture` readback overhead.
- **Photo Editor reuse:** Extract `camera.rs` + `gpu_viewport.rs` into a shared internal viewport module if `crates/sharex-nsh-photo-editor` adopts the same renderer.

## 8. Acceptance Criteria

- **Freehand live visibility & high-Hz pacing:** Dragging Freehand across the canvas renders the smoothed stroke continuously on every coalesced frame before `on_mouse_up` on Linux, Windows, and macOS without quadratic stalls on long scribbles or repaint flooding under 1000 Hz pointer input (covered by automated regression test + live desktop smoke check).
- **Zero chrome churn on drag:** Toolbars, sidebars, and title bar do not re-run layout or signal updates during pointer-move, pan, or zoom frames.
- **Zero UI-thread stalls on export/open:** Copy, Save, Save As, and Open Image on 4K/8K captures flatten, encode (fast no-filter PNG), decode, and write off the UI thread so the editor stays responsive throughout.
- **Zoom memory ceiling:** Memory usage at 400% zoom on a 3840x2160 capture remains within +10% of 100% zoom (no `(iw * zoom)` backing-store scaling).
- **Interactive frame pacing:** 4K capture pan, zoom, shape drag, and Freehand strokes hold smooth interactive frame rates without stalls on Linux, Windows, and macOS, and return to 0% GPU/CPU wake rate when idle (`animating() == false`).
- **Export & multi-DPI visual parity:** Flattened PNG output from `sharex-render` matches existing `sharex-nsh-editor` / `sharex-render` tests bit-for-bit, and multi-DPI (`1.0x`, `1.5x`, `2.0x`) pixel-diff smoke tests confirm live preview and partial updates stay aligned with full renders.
- **Headless & Region Capture compatibility:** Existing `cargo test --locked -p sharex-nsh-editor -p sharex-nsh-region` suites pass without requiring a hardware GPU.

## 9. Non-Goals & Risks

- **Non-goal:** Adding TSX / QuickJS (`nsh-js`) to ShareX-Canary.
- **Non-goal:** Replacing `sharex-render` for final Copy/Save/Upload flattening.
- **Risk (GPU vs `sharex-render` effect parity):** Live WGSL Blur/Spotlight preview radii must be calibrated against `sharex-render` so there is no visible jump on `on_mouse_up` when the annotation commits.
- **Risk (detached `app_window()` GPU lifecycle):** Verified early by Phase 0 before investing in Phase 2/3 shaders.

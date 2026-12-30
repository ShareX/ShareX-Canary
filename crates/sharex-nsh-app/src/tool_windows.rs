//! Shared state, helpers, and root window host for all ShareX Tool windows (Package C, #2009).
//!
//! Each tool opens in its own NSH OS window (`nsh_core::element::desktop::window`) matching the
//! GPUI Rust app, while reusing existing pure-Rust backends (`sharex-tools`, `sharex-ocr`,
//! `sharex-background-remover`, `sharex-image-effects`, `sharex-imaging`, `sharex-record`,
//! `sharex-uploaders`).

#[allow(unused_imports)]
use crate::file_dialog_compat::{OpenDialog, SaveDialog, pick_paths, pick_save_path};
use std::path::PathBuf;
use std::sync::Arc;

use image::RgbaImage;
use nsh_base::{button, input, switch};
use nsh_core::{
    desktop::{WindowAttributes, WindowPosition},
    element::{AnyElement, ImageSrc, desktop::window as app_window},
    file_dialog::FileFilter,
    geometry::{bounds, point, px, size},
    prelude::*,
};
use sharex_l10n::{main as m, tools as tl, tr};
use sharex_nsh_ui::{ActionVariant, Rgba8Ext, ShareXTheme, card, icon, setting_slider};
use sharex_theme::Rgba8;

use crate::{store::AppStore, store_settings::headless, tools_views::ActiveTool};

/// Reactive open flags and handoff payloads for all dedicated Tool windows.
#[derive(Clone, Copy)]
pub struct ToolHub {
    // Slice 1a: core image & utility tools
    pub color_picker_open: Signal<bool>,
    pub color_picker_rev: Signal<u64>,
    pub qr_code_open: Signal<bool>,
    pub qr_code_rev: Signal<u64>,
    pub qr_initial_text: Signal<Option<String>>,
    pub qr_initial_file: Signal<Option<PathBuf>>,
    pub hash_checker_open: Signal<bool>,
    pub hash_checker_rev: Signal<u64>,
    pub hash_initial_file: Signal<Option<PathBuf>>,
    pub ocr_open: Signal<bool>,
    pub ocr_rev: Signal<u64>,
    pub ocr_initial_image: Signal<Option<Arc<RgbaImage>>>,
    pub ocr_initial_path: Signal<Option<PathBuf>>,
    pub bg_remover_open: Signal<bool>,
    pub bg_remover_rev: Signal<u64>,
    pub bg_initial_path: Signal<Option<PathBuf>>,
    pub clipboard_viewer_open: Signal<bool>,
    pub clipboard_viewer_rev: Signal<u64>,
    pub image_effects_open: Signal<bool>,
    pub image_effects_rev: Signal<u64>,
    pub image_effects_presets_rev: Signal<u64>,
    pub image_effects_initial_image: Signal<Option<Arc<RgbaImage>>>,
    pub image_effects_browser_open: Signal<bool>,
    pub image_effects_packager_open: Signal<bool>,
    pub image_effects_packager_preset:
        Signal<Option<sharex_core::image_effects::ImageEffectPreset>>,
    // Slice 1b: batch image tools, metadata, and image viewer
    pub image_resizer_open: Signal<bool>,
    pub image_resizer_rev: Signal<u64>,
    pub image_resizer_initial_file: Signal<Option<PathBuf>>,
    pub image_converter_open: Signal<bool>,
    pub image_converter_rev: Signal<u64>,
    pub image_combiner_open: Signal<bool>,
    pub image_combiner_rev: Signal<u64>,
    pub image_splitter_open: Signal<bool>,
    pub image_splitter_rev: Signal<u64>,
    pub image_thumbnailer_open: Signal<bool>,
    pub image_thumbnailer_rev: Signal<u64>,
    pub image_watermark_open: Signal<bool>,
    pub image_watermark_rev: Signal<u64>,
    pub image_comparer_open: Signal<bool>,
    pub image_comparer_rev: Signal<u64>,
    pub icon_converter_open: Signal<bool>,
    pub icon_converter_rev: Signal<u64>,
    pub metadata_open: Signal<bool>,
    pub metadata_rev: Signal<u64>,
    pub metadata_initial_file: Signal<Option<PathBuf>>,
    pub image_viewer_open: Signal<bool>,
    pub image_viewer_rev: Signal<u64>,
    pub image_viewer_initial_file: Signal<Option<PathBuf>>,
    // Slice 2: system, network, diagnostics, borderless, and AI analyze tools
    pub directory_indexer_open: Signal<bool>,
    pub directory_indexer_rev: Signal<u64>,
    pub inspect_window_open: Signal<bool>,
    pub inspect_window_rev: Signal<u64>,
    pub monitor_test_open: Signal<bool>,
    pub monitor_test_rev: Signal<u64>,
    pub display_diagnostics_open: Signal<bool>,
    pub display_diagnostics_rev: Signal<u64>,
    pub borderless_window_open: Signal<bool>,
    pub borderless_window_rev: Signal<u64>,
    pub network_monitor_open: Signal<bool>,
    pub network_monitor_rev: Signal<u64>,
    pub analyze_image_open: Signal<bool>,
    pub analyze_image_rev: Signal<u64>,
    pub analyze_image_initial_file: Signal<Option<PathBuf>>,
    pub analyze_image_initial_image: Signal<Option<Arc<RgbaImage>>>,
    pub analyze_image_options_open: Signal<bool>,
    pub analyze_image_options_rev: Signal<u64>,
    // Slice 3: video & animated GIF tools
    pub gif_maker_open: Signal<bool>,
    pub gif_maker_rev: Signal<u64>,
    pub gif_trimmer_open: Signal<bool>,
    pub gif_trimmer_rev: Signal<u64>,
    pub gif_trimmer_initial_file: Signal<Option<PathBuf>>,
    pub video_converter_open: Signal<bool>,
    pub video_converter_rev: Signal<u64>,
    pub video_player_open: Signal<bool>,
    pub video_player_rev: Signal<u64>,
    pub video_player_initial_file: Signal<Option<PathBuf>>,
    pub video_thumbnailer_open: Signal<bool>,
    pub video_thumbnailer_rev: Signal<u64>,
    pub video_editor_open: Signal<bool>,
    /// The files to put on the Video editor's timeline, taken by its window.
    pub video_editor_files: Signal<Vec<PathBuf>>,
    pub audio_editor_open: Signal<bool>,
    /// The file for the Audio editor, taken by its window.
    pub audio_editor_files: Signal<Vec<PathBuf>>,
    pub video_trimmer_open: Signal<bool>,
    pub video_trimmer_rev: Signal<u64>,
    pub video_trimmer_initial_file: Signal<Option<PathBuf>>,
    // Slice 4: screen & remote storage tools
    pub auto_capture_open: Signal<bool>,
    pub auto_capture_rev: Signal<u64>,
    pub auto_capture_running: Signal<bool>,
    pub auto_capture_autostart: Signal<bool>,
    pub scrolling_capture_open: Signal<bool>,
    pub scrolling_capture_rev: Signal<u64>,
    pub ruler_open: Signal<bool>,
    pub ruler_rev: Signal<u64>,
    pub mouse_highlighter_open: Signal<bool>,
    pub mouse_highlighter_rev: Signal<u64>,
    pub screen_color_picker_open: Signal<bool>,
    pub screen_color_picker_rev: Signal<u64>,
    pub remote_storage_open: Signal<bool>,
    pub remote_storage_rev: Signal<u64>,
}

impl ToolHub {
    pub fn new() -> Self {
        Self {
            color_picker_open: signal(false),
            color_picker_rev: signal(0),
            qr_code_open: signal(false),
            qr_code_rev: signal(0),
            qr_initial_text: signal(None),
            qr_initial_file: signal(None),
            hash_checker_open: signal(false),
            hash_checker_rev: signal(0),
            hash_initial_file: signal(None),
            ocr_open: signal(false),
            ocr_rev: signal(0),
            ocr_initial_image: signal(None),
            ocr_initial_path: signal(None),
            bg_remover_open: signal(false),
            bg_remover_rev: signal(0),
            bg_initial_path: signal(None),
            clipboard_viewer_open: signal(false),
            clipboard_viewer_rev: signal(0),
            image_effects_open: signal(false),
            image_effects_rev: signal(0),
            image_effects_presets_rev: signal(0),
            image_effects_initial_image: signal(None),
            image_effects_browser_open: signal(false),
            image_effects_packager_open: signal(false),
            image_effects_packager_preset: signal(None),
            image_resizer_open: signal(false),
            image_resizer_rev: signal(0),
            image_resizer_initial_file: signal(None),
            image_converter_open: signal(false),
            image_converter_rev: signal(0),
            image_combiner_open: signal(false),
            image_combiner_rev: signal(0),
            image_splitter_open: signal(false),
            image_splitter_rev: signal(0),
            image_thumbnailer_open: signal(false),
            image_thumbnailer_rev: signal(0),
            image_watermark_open: signal(false),
            image_watermark_rev: signal(0),
            image_comparer_open: signal(false),
            image_comparer_rev: signal(0),
            icon_converter_open: signal(false),
            icon_converter_rev: signal(0),
            metadata_open: signal(false),
            metadata_rev: signal(0),
            metadata_initial_file: signal(None),
            image_viewer_open: signal(false),
            image_viewer_rev: signal(0),
            image_viewer_initial_file: signal(None),
            directory_indexer_open: signal(false),
            directory_indexer_rev: signal(0),
            inspect_window_open: signal(false),
            inspect_window_rev: signal(0),
            monitor_test_open: signal(false),
            monitor_test_rev: signal(0),
            display_diagnostics_open: signal(false),
            display_diagnostics_rev: signal(0),
            borderless_window_open: signal(false),
            borderless_window_rev: signal(0),
            network_monitor_open: signal(false),
            network_monitor_rev: signal(0),
            analyze_image_open: signal(false),
            analyze_image_rev: signal(0),
            analyze_image_initial_file: signal(None),
            analyze_image_initial_image: signal(None),
            analyze_image_options_open: signal(false),
            analyze_image_options_rev: signal(0),
            gif_maker_open: signal(false),
            gif_maker_rev: signal(0),
            gif_trimmer_open: signal(false),
            gif_trimmer_rev: signal(0),
            gif_trimmer_initial_file: signal(None),
            video_converter_open: signal(false),
            video_converter_rev: signal(0),
            video_player_open: signal(false),
            video_player_rev: signal(0),
            video_player_initial_file: signal(None),
            video_thumbnailer_open: signal(false),
            video_thumbnailer_rev: signal(0),
            video_editor_open: signal(false),
            video_editor_files: signal(Vec::new()),
            audio_editor_open: signal(false),
            audio_editor_files: signal(Vec::new()),
            video_trimmer_open: signal(false),
            video_trimmer_rev: signal(0),
            video_trimmer_initial_file: signal(None),
            auto_capture_open: signal(false),
            auto_capture_rev: signal(0),
            auto_capture_running: signal(false),
            auto_capture_autostart: signal(false),
            scrolling_capture_open: signal(false),
            scrolling_capture_rev: signal(0),
            ruler_open: signal(false),
            ruler_rev: signal(0),
            mouse_highlighter_open: signal(false),
            mouse_highlighter_rev: signal(0),
            screen_color_picker_open: signal(false),
            screen_color_picker_rev: signal(0),
            remote_storage_open: signal(false),
            remote_storage_rev: signal(0),
        }
    }

    /// Opens the dedicated NSH window for `tool`. Returns `true` when handled by a tool window,
    /// or `false` if the tool still lives on the fallback Tools page.
    pub fn open_window(&self, tool: ActiveTool) -> bool {
        match tool {
            ActiveTool::ColorPicker => {
                self.color_picker_rev.update(|n| *n += 1);
                self.color_picker_open.set(true);
                true
            }
            ActiveTool::QrCode => {
                self.qr_code_rev.update(|n| *n += 1);
                self.qr_code_open.set(true);
                true
            }
            ActiveTool::HashChecker => {
                self.hash_checker_rev.update(|n| *n += 1);
                self.hash_checker_open.set(true);
                true
            }
            ActiveTool::Ocr => {
                self.ocr_rev.update(|n| *n += 1);
                self.ocr_open.set(true);
                true
            }
            ActiveTool::BackgroundRemover => {
                self.bg_remover_rev.update(|n| *n += 1);
                self.bg_remover_open.set(true);
                true
            }
            ActiveTool::ClipboardViewer => {
                self.clipboard_viewer_rev.update(|n| *n += 1);
                self.clipboard_viewer_open.set(true);
                true
            }
            ActiveTool::ImageEffects => {
                self.image_effects_rev.update(|n| *n += 1);
                self.image_effects_open.set(true);
                true
            }
            ActiveTool::ImageResizer => {
                self.image_resizer_rev.update(|n| *n += 1);
                self.image_resizer_open.set(true);
                true
            }
            ActiveTool::ImageConverter => {
                self.image_converter_rev.update(|n| *n += 1);
                self.image_converter_open.set(true);
                true
            }
            ActiveTool::ImageCombiner | ActiveTool::ImageStudio => {
                self.image_combiner_rev.update(|n| *n += 1);
                self.image_combiner_open.set(true);
                true
            }
            ActiveTool::ImageSplitter => {
                self.image_splitter_rev.update(|n| *n += 1);
                self.image_splitter_open.set(true);
                true
            }
            ActiveTool::ImageThumbnailer => {
                self.image_thumbnailer_rev.update(|n| *n += 1);
                self.image_thumbnailer_open.set(true);
                true
            }
            ActiveTool::ImageWatermark => {
                self.image_watermark_rev.update(|n| *n += 1);
                self.image_watermark_open.set(true);
                true
            }
            ActiveTool::ImageComparer => {
                self.image_comparer_rev.update(|n| *n += 1);
                self.image_comparer_open.set(true);
                true
            }
            ActiveTool::IconConverter => {
                self.icon_converter_rev.update(|n| *n += 1);
                self.icon_converter_open.set(true);
                true
            }
            ActiveTool::MetadataViewer => {
                self.metadata_rev.update(|n| *n += 1);
                self.metadata_open.set(true);
                true
            }
            ActiveTool::ImageViewer => {
                self.image_viewer_rev.update(|n| *n += 1);
                self.image_viewer_open.set(true);
                true
            }
            ActiveTool::DirectoryIndexer => {
                self.directory_indexer_rev.update(|n| *n += 1);
                self.directory_indexer_open.set(true);
                true
            }
            ActiveTool::InspectWindow => {
                self.inspect_window_rev.update(|n| *n += 1);
                self.inspect_window_open.set(true);
                true
            }
            ActiveTool::MonitorTest => {
                self.monitor_test_rev.update(|n| *n += 1);
                self.monitor_test_open.set(true);
                true
            }
            ActiveTool::DisplayDiagnostics => {
                self.display_diagnostics_rev.update(|n| *n += 1);
                self.display_diagnostics_open.set(true);
                true
            }
            ActiveTool::BorderlessWindow => {
                self.borderless_window_rev.update(|n| *n += 1);
                self.borderless_window_open.set(true);
                true
            }
            ActiveTool::NetworkMonitor => {
                self.network_monitor_rev.update(|n| *n += 1);
                self.network_monitor_open.set(true);
                true
            }
            ActiveTool::AnalyzeImage => {
                self.analyze_image_rev.update(|n| *n += 1);
                self.analyze_image_open.set(true);
                true
            }
            ActiveTool::AnimatedGifMaker => {
                self.gif_maker_rev.update(|n| *n += 1);
                self.gif_maker_open.set(true);
                true
            }
            ActiveTool::AnimatedGifTrimmer => {
                self.gif_trimmer_rev.update(|n| *n += 1);
                self.gif_trimmer_open.set(true);
                true
            }
            ActiveTool::VideoConverter => {
                self.video_converter_rev.update(|n| *n += 1);
                self.video_converter_open.set(true);
                true
            }
            ActiveTool::VideoPlayer => {
                self.video_player_rev.update(|n| *n += 1);
                self.video_player_open.set(true);
                true
            }
            ActiveTool::VideoThumbnailer => {
                self.video_thumbnailer_rev.update(|n| *n += 1);
                self.video_thumbnailer_open.set(true);
                true
            }
            ActiveTool::VideoEditor => {
                self.video_editor_open.set(true);
                true
            }
            ActiveTool::AudioEditor => {
                self.audio_editor_open.set(true);
                true
            }
            ActiveTool::VideoTrimmer => {
                self.video_trimmer_rev.update(|n| *n += 1);
                self.video_trimmer_open.set(true);
                true
            }
            ActiveTool::AutoCapture => {
                self.auto_capture_rev.update(|n| *n += 1);
                self.auto_capture_open.set(true);
                true
            }
            ActiveTool::ScrollingCapture => {
                self.scrolling_capture_rev.update(|n| *n += 1);
                self.scrolling_capture_open.set(true);
                true
            }
            ActiveTool::Ruler => {
                self.ruler_rev.update(|n| *n += 1);
                self.ruler_open.set(true);
                true
            }
            ActiveTool::MouseHighlighter => {
                self.mouse_highlighter_rev.update(|n| *n += 1);
                self.mouse_highlighter_open.set(true);
                true
            }
            ActiveTool::ScreenColorPicker => {
                self.screen_color_picker_rev.update(|n| *n += 1);
                self.screen_color_picker_open.set(true);
                true
            }
            ActiveTool::RemoteStorageBrowser => {
                self.remote_storage_rev.update(|n| *n += 1);
                self.remote_storage_open.set(true);
                true
            }
            _ => false,
        }
    }
}

/// Mounts a secondary window lazily on the first time `should_mount` becomes `true`, then keeps it
/// mounted so window-local signals and history persist across close/reopen while avoiding eager
/// signal/closure setup during cold startup.
pub(crate) fn lazy_window<E: IntoElement + 'static>(
    should_mount: impl Fn() -> bool + 'static,
    builder: impl Fn() -> E + 'static,
) -> impl IntoElement {
    let mounted = signal(false);
    when(
        move || {
            if !mounted.get_untracked() && should_mount() {
                mounted.set(true);
            }
            mounted.get()
        },
        builder,
    )
}

/// Mounts every dedicated NSH tool window lazily under `App`.
pub(crate) fn all_tool_windows(store: AppStore) -> impl IntoElement {
    let t = store.tools;
    view()
        .child(lazy_window(
            move || t.color_picker_open.get(),
            move || crate::tool_color_picker::color_picker_window(store),
        ))
        .child(lazy_window(
            move || t.qr_code_open.get(),
            move || crate::tool_qr_code::qr_code_window(store),
        ))
        .child(lazy_window(
            move || t.hash_checker_open.get(),
            move || crate::tool_hash_checker::hash_checker_window(store),
        ))
        .child(lazy_window(
            move || t.ocr_open.get(),
            move || crate::tool_ocr::ocr_window(store),
        ))
        .child(lazy_window(
            move || t.bg_remover_open.get(),
            move || crate::tool_background_remover::background_remover_window(store),
        ))
        .child(lazy_window(
            move || t.clipboard_viewer_open.get(),
            move || crate::tool_clipboard_viewer::clipboard_viewer_window(store),
        ))
        .child(lazy_window(
            move || t.image_effects_open.get(),
            move || crate::tool_image_effects::image_effects_window(store),
        ))
        .child(lazy_window(
            move || t.image_effects_browser_open.get(),
            move || crate::image_effects_browser::image_effects_browser_window(store),
        ))
        .child(lazy_window(
            move || t.image_effects_packager_open.get(),
            move || crate::tool_image_effects::image_effects_packager_window(store),
        ))
        .child(lazy_window(
            move || t.image_resizer_open.get(),
            move || crate::tool_image_batch::image_resizer_window(store),
        ))
        .child(lazy_window(
            move || t.image_converter_open.get(),
            move || crate::tool_image_batch::image_converter_window(store),
        ))
        .child(lazy_window(
            move || t.image_thumbnailer_open.get(),
            move || crate::tool_image_batch::image_thumbnailer_window(store),
        ))
        .child(lazy_window(
            move || t.image_watermark_open.get(),
            move || crate::tool_image_batch::image_watermark_window(store),
        ))
        .child(lazy_window(
            move || t.image_combiner_open.get(),
            move || crate::tool_image_compose::image_combiner_window(store),
        ))
        .child(lazy_window(
            move || t.image_splitter_open.get(),
            move || crate::tool_image_compose::image_splitter_window(store),
        ))
        .child(lazy_window(
            move || t.image_comparer_open.get(),
            move || crate::tool_image_compose::image_comparer_window(store),
        ))
        .child(lazy_window(
            move || t.icon_converter_open.get(),
            move || crate::tool_image_compose::icon_converter_window(store),
        ))
        .child(lazy_window(
            move || t.metadata_open.get(),
            move || crate::tool_metadata_viewer::metadata_window(store),
        ))
        .child(lazy_window(
            move || t.image_viewer_open.get(),
            move || crate::tool_metadata_viewer::image_viewer_window(store),
        ))
        .child(lazy_window(
            move || t.directory_indexer_open.get(),
            move || crate::tool_system_tools::directory_indexer_window(store),
        ))
        .child(lazy_window(
            move || t.inspect_window_open.get(),
            move || crate::tool_system_tools::inspect_window(store),
        ))
        .child(lazy_window(
            move || t.monitor_test_open.get(),
            move || crate::tool_system_tools::monitor_test_window(store),
        ))
        .child(lazy_window(
            move || t.display_diagnostics_open.get(),
            move || crate::tool_system_tools::display_diagnostics_window(store),
        ))
        .child(lazy_window(
            move || t.borderless_window_open.get(),
            move || crate::tool_system_tools::borderless_window_window(store),
        ))
        .child(lazy_window(
            move || t.network_monitor_open.get(),
            move || crate::tool_network_analyze::network_monitor_window(store),
        ))
        .child(lazy_window(
            move || t.analyze_image_open.get(),
            move || crate::tool_network_analyze::analyze_image_window(store),
        ))
        .child(lazy_window(
            move || t.analyze_image_options_open.get(),
            move || crate::tool_network_analyze::analyze_image_options_window(store),
        ))
        .child(lazy_window(
            move || t.gif_maker_open.get(),
            move || crate::tool_video_gif::animated_gif_maker_window(store),
        ))
        .child(lazy_window(
            move || t.gif_trimmer_open.get(),
            move || crate::tool_video_gif::animated_gif_trimmer_window(store),
        ))
        .child(lazy_window(
            move || t.video_converter_open.get(),
            move || crate::tool_video_tools::video_converter_window(store),
        ))
        .child(lazy_window(
            move || t.video_player_open.get(),
            move || crate::tool_video_tools::video_player_window(store),
        ))
        .child(lazy_window(
            move || t.video_thumbnailer_open.get(),
            move || crate::tool_video_tools::video_thumbnailer_window(store),
        ))
        .child(lazy_window(
            move || t.video_editor_open.get(),
            move || crate::video_editor::window(store),
        ))
        .child(lazy_window(
            move || t.audio_editor_open.get(),
            move || crate::audio_editor::window(store),
        ))
        .child(lazy_window(
            move || t.video_trimmer_open.get(),
            move || {
                sharex_nsh_video_trimmer::video_editor_window(
                    sharex_nsh_video_trimmer::VideoEditorProps {
                        theme: store.theme,
                        open: t.video_trimmer_open,
                        rev: t.video_trimmer_rev,
                        initial_file: t.video_trimmer_initial_file,
                        ffmpeg_path: std::sync::Arc::new(
                            crate::tool_video_tools::resolved_ffmpeg_path,
                        ),
                        headless: crate::store_settings::headless(),
                    },
                )
            },
        ))
        .child(lazy_window(
            move || t.auto_capture_open.get() || t.auto_capture_autostart.get(),
            move || crate::tool_screen_tools::auto_capture_window(store),
        ))
        .child(lazy_window(
            move || t.scrolling_capture_open.get(),
            move || crate::tool_screen_tools::scrolling_capture_window(store),
        ))
        .child(lazy_window(
            move || t.ruler_open.get(),
            move || crate::tool_screen_tools::ruler_window(store),
        ))
        .child(lazy_window(
            move || t.mouse_highlighter_open.get(),
            move || crate::tool_screen_tools::mouse_highlighter_settings_window(store),
        ))
        .child(lazy_window(
            move || t.screen_color_picker_open.get(),
            move || crate::tool_screen_tools::screen_color_picker_window(store),
        ))
        .child(lazy_window(
            move || t.remote_storage_open.get(),
            move || crate::tool_remote_browser::remote_storage_browser_window(store),
        ))
}

/// Helper to create a standard centered NSH tool window.
pub(crate) fn tool_window(
    id: &'static str,
    title: impl IntoReactive<String> + 'static,
    width: f32,
    height: f32,
    min_width: f32,
    min_height: f32,
    open: Signal<bool>,
    on_close: impl Fn() + 'static,
    body: impl Fn() -> AnyElement + 'static,
) -> impl IntoElement {
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(min_width), px(min_height))));
    app_window()
        .id(id)
        .title(title)
        .default_size(size(px(width), px(height)))
        .default_position(WindowPosition::Center)
        .attributes(attrs)
        .open(move || open.get())
        .on_close_press(move |_| {
            open.set(false);
            on_close();
        })
        .content(body)
}

/// Styled ShareX action button with optional icon and enabled state.
pub(crate) fn tool_btn(
    t: ShareXTheme,
    icon_key: Option<&'static str>,
    label: impl IntoReactive<SharedString> + 'static,
    variant: ActionVariant,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let mut b = button()
        .disabled(move || !enabled())
        .on_press(move || {
            if enabled() {
                on_press();
            }
        })
        .flex_row()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(32.0))
        .px_3()
        .rounded(px(4.0))
        .bg(move || match variant {
            ActionVariant::Primary => t.accent(),
            ActionVariant::Secondary => t.control_bg(),
            ActionVariant::Ghost => Hsla::transparent_black(),
        })
        .border_1()
        .border_color(move || match variant {
            ActionVariant::Primary => t.accent_border(),
            ActionVariant::Secondary => t.control_border(),
            ActionVariant::Ghost => Hsla::transparent_black(),
        })
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.45));

    if let Some(k) = icon_key {
        b = b.child(
            view()
                .text_color(move || match variant {
                    ActionVariant::Primary => t.accent_fg(),
                    _ => t.text(),
                })
                .child(icon(k, 14.0)),
        );
    }
    b.child(
        text(label)
            .text_size(px(13.0))
            .text_color(move || match variant {
                ActionVariant::Primary => t.accent_fg(),
                _ => t.text(),
            }),
    )
}

/// Compact icon-only button with an accessible label matching its GPUI tooltip.
pub(crate) fn tool_icon_btn(
    t: ShareXTheme,
    icon_key: &'static str,
    label: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    button()
        .accessibility_label(label)
        .disabled(move || !enabled())
        .on_press(move || {
            if enabled() {
                on_press();
            }
        })
        .flex_row()
        .items_center()
        .justify_center()
        .size(px(32.0))
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .active(|s| s.opacity(0.78))
        .disabled_style(|s| s.opacity(0.45))
        .child(
            view()
                .text_color(move || t.text())
                .child(icon(icon_key, 15.0)),
        )
}

/// Single-line input box in ShareX style.
pub(crate) fn tool_input(
    t: ShareXTheme,
    value: Signal<String>,
    placeholder: impl Into<String>,
) -> impl IntoElement {
    let ph: String = placeholder.into();
    input()
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(ph)
        .h(px(32.0))
        .px_2()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .text_color(move || t.text())
}

/// Reactive input box backed by custom getter/setter closures.
pub(crate) fn tool_input_fn(
    t: ShareXTheme,
    value: impl Fn() -> String + 'static,
    on_change: impl Fn(&str) + 'static,
    placeholder: impl Into<String>,
    disabled: impl Fn() -> bool + Copy + 'static,
) -> impl IntoElement {
    let ph: String = placeholder.into();
    input()
        .value(value)
        .on_change(on_change)
        .placeholder(ph)
        .disabled(disabled)
        .h(px(32.0))
        .px_2()
        .rounded(px(4.0))
        .bg(move || t.control_bg())
        .border_1()
        .border_color(move || t.control_border())
        .text_color(move || t.text())
}

/// Compact toggle switch with label (ShareX CheckBox/ToggleSwitch parity).
pub(crate) fn tool_checkbox(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
    checked: impl Fn() -> bool + Copy + 'static,
    on_toggle: impl Fn(bool) + 'static,
) -> impl IntoElement {
    view()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .child(
            switch()
                .checked(checked)
                .on_change(move |v: &bool| on_toggle(*v))
                .w(px(36.0))
                .h(px(20.0))
                .rounded(px(10.0))
                .bg(move || {
                    if checked() {
                        t.accent()
                    } else {
                        t.control_bg()
                    }
                })
                .border_1()
                .border_color(move || {
                    if checked() {
                        t.accent_border()
                    } else {
                        t.control_border()
                    }
                })
                .child(
                    view()
                        .size(px(14.0))
                        .rounded(px(7.0))
                        .bg(move || {
                            if checked() {
                                t.accent_fg()
                            } else {
                                t.text_secondary()
                            }
                        })
                        .ml(move || if checked() { px(18.0) } else { px(2.0) }),
                ),
        )
        .child(text(label).text_size(px(13.0)).text_color(move || t.text()))
}

pub(crate) fn caption(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
) -> impl IntoElement {
    text(label)
        .text_size(px(12.0))
        .text_color(move || t.text_secondary())
}

pub(crate) fn body_text(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
) -> impl IntoElement {
    text(label).text_size(px(13.0)).text_color(move || t.text())
}

pub(crate) fn panel_heading(
    t: ShareXTheme,
    label: impl IntoReactive<SharedString> + 'static,
) -> impl IntoElement {
    text(label)
        .text_size(px(14.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(move || t.text())
}

pub(crate) fn image_filter() -> FileFilter {
    FileFilter::new(
        tr(m::MainWindow_FilterImages),
        [
            "png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff", "ico",
        ],
    )
}

pub(crate) fn all_files_filter() -> FileFilter {
    FileFilter::new(tr(tl::VideoTrimmer_AllFiles), ["*"])
}

pub(crate) fn css_file_filter() -> FileFilter {
    FileFilter::new(tr(tl::DirectoryIndexerWindow_CSS_files), ["css"])
}

pub(crate) fn video_animation_filter() -> FileFilter {
    FileFilter::new(
        tr(tl::VideoConverterWindow_Video_animation_files),
        [
            "mp4", "mkv", "webm", "mov", "avi", "flv", "wmv", "m4v", "gif", "webp", "apng",
        ],
    )
}

pub(crate) fn video_files_filter() -> FileFilter {
    FileFilter::new(
        tr(tl::VideoThumbnailerWindow_Video_files),
        ["mp4", "mkv", "webm", "mov", "avi", "flv", "wmv", "m4v"],
    )
}

#[allow(dead_code)]
pub(crate) fn wave_audio_filter() -> FileFilter {
    FileFilter::new(tr(m::TaskSettingsWindow_WaveAudio), ["wav"])
}

pub(crate) fn pick_image_file(title: String, then: impl FnOnce(PathBuf) + 'static) {
    let picked = pick_paths(OpenDialog::files().filter(image_filter()).title(title));
    spawn(async move {
        if let Ok(Some(paths)) = picked.await
            && let Some(path) = paths.into_iter().next()
        {
            then(path);
        }
    });
}

pub(crate) fn pick_any_file(title: String, then: impl FnOnce(PathBuf) + 'static) {
    let picked = pick_paths(OpenDialog::files().title(title));
    spawn(async move {
        if let Ok(Some(paths)) = picked.await
            && let Some(path) = paths.into_iter().next()
        {
            then(path);
        }
    });
}

pub(crate) fn pick_folder(title: String, then: impl FnOnce(PathBuf) + 'static) {
    let picked = pick_paths(OpenDialog::folders().title(title));
    spawn(async move {
        if let Ok(Some(paths)) = picked.await
            && let Some(path) = paths.into_iter().next()
        {
            then(path);
        }
    });
}

pub(crate) fn pick_save_file(
    file_name: String,
    filters: Vec<FileFilter>,
    then: impl FnOnce(PathBuf) + 'static,
) {
    let mut dlg = SaveDialog::new().file_name(file_name);
    for f in filters {
        dlg = dlg.filter(f);
    }
    let picked = pick_save_path(dlg);
    spawn(async move {
        if let Ok(Some(path)) = picked.await {
            then(path);
        }
    });
}

pub(crate) fn copy_text_to_clipboard(text_val: String) -> Result<(), String> {
    if headless() {
        return Ok(());
    }
    sharex_core::clipboard::copy_text(&text_val).map_err(|e| e.to_string())
}

pub(crate) fn copy_image_to_clipboard(img: &RgbaImage) -> Result<(), String> {
    if headless() {
        return Ok(());
    }
    sharex_core::clipboard::copy_image(img).map_err(|e| e.to_string())
}

pub(crate) fn read_clipboard_text() -> Option<String> {
    if headless() {
        return None;
    }
    arboard::Clipboard::new().ok()?.get_text().ok()
}

pub(crate) fn read_clipboard_image() -> Option<RgbaImage> {
    if headless() {
        return None;
    }
    let data = arboard::Clipboard::new().ok()?.get_image().ok()?;
    RgbaImage::from_raw(
        data.width as u32,
        data.height as u32,
        data.bytes.into_owned(),
    )
}

pub(crate) fn rgba_to_src(img: &RgbaImage) -> ImageSrc {
    ImageSrc::rgba(img.width(), img.height(), img.as_raw().clone())
}

/// Fits an image of `(iw, ih)` inside `(cw, ch)` while preserving aspect ratio.
pub(crate) fn fit_rect(iw: f32, ih: f32, cw: f32, ch: f32) -> (f32, f32, f32, f32) {
    if iw <= 0.0 || ih <= 0.0 || cw <= 0.0 || ch <= 0.0 {
        return (0.0, 0.0, cw, ch);
    }
    let scale = (cw / iw).min(ch / ih).min(1.0);
    let dw = (iw * scale).max(1.0);
    let dh = (ih * scale).max(1.0);
    ((cw - dw) * 0.5, (ch - dh) * 0.5, dw, dh)
}

/// Reusable before/after image comparison view (Background Remover & Image Comparer) with a split slider.
pub(crate) fn comparison_slider_view(
    t: ShareXTheme,
    left: Signal<Option<Arc<RgbaImage>>>,
    right: Signal<Option<Arc<RgbaImage>>>,
    split: Signal<f64>,
    width: f32,
    height: f32,
    empty_text: &'static str,
) -> impl IntoElement {
    let composite = computed(move || {
        let l = left.get();
        let r = right.get();
        let pos = split.get().clamp(0.0, 1.0);
        match (l, r) {
            (None, None) => None,
            (Some(img), None) | (None, Some(img)) => {
                Some((rgba_to_src(&img), img.width(), img.height()))
            }
            (Some(li), Some(ri)) => {
                let w = li.width().max(ri.width());
                let h = li.height().max(ri.height());
                let split_x = ((w as f64) * pos).round() as u32;
                let mut out = RgbaImage::new(w, h);
                for y in 0..h {
                    for x in 0..w {
                        // Draw checkerboard behind transparent pixels.
                        let light = ((x / 10) + (y / 10)) % 2 == 0;
                        let bg = if light {
                            [220u8, 220, 220, 255]
                        } else {
                            [180u8, 180, 180, 255]
                        };
                        let src_px = if x < split_x {
                            if x < li.width() && y < li.height() {
                                li.get_pixel(x, y).0
                            } else {
                                [0, 0, 0, 0]
                            }
                        } else if x < ri.width() && y < ri.height() {
                            ri.get_pixel(x, y).0
                        } else {
                            [0, 0, 0, 0]
                        };
                        let a = src_px[3] as f32 / 255.0;
                        let blend = |fg: u8, b: u8| {
                            ((fg as f32 * a) + (b as f32 * (1.0 - a))).round() as u8
                        };
                        let px_out = if x == split_x && w > 2 {
                            [30, 144, 255, 255]
                        } else {
                            [
                                blend(src_px[0], bg[0]),
                                blend(src_px[1], bg[1]),
                                blend(src_px[2], bg[2]),
                                255,
                            ]
                        };
                        out.put_pixel(x, y, image::Rgba(px_out));
                    }
                }
                Some((rgba_to_src(&out), w, h))
            }
        }
    });

    card(t)
        .flex_1()
        .gap_2()
        .child(
            view()
                .flex_1()
                .items_center()
                .justify_center()
                .min_h(px(height))
                .rounded(px(4.0))
                .bg(move || t.bg_panel())
                .child(when(
                    move || composite.with(|c| c.is_some()),
                    move || {
                        canvas(move || {
                            let mut p = Painter::new();
                            if let Some((ref src, iw, ih)) = composite.get() {
                                let (ox, oy, dw, dh) =
                                    fit_rect(iw as f32, ih as f32, width, height);
                                p = p.draw_image_src(
                                    src,
                                    bounds(point(px(ox), px(oy)), size(px(dw), px(dh))),
                                );
                            }
                            p
                        })
                        .w(px(width))
                        .h(px(height))
                    },
                ))
                .child(when(
                    move || composite.with(|c| c.is_none()),
                    move || caption(t, empty_text),
                )),
        )
        .child(when(
            move || left.with(|l| l.is_some()) && right.with(|r| r.is_some()),
            move || {
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(caption(t, move || {
                        format!("{}%", (split.get() * 100.0).round() as i32)
                    }))
                    .child(view().flex_1().child(setting_slider(
                        t,
                        "Split",
                        0.0,
                        100.0,
                        1.0,
                        move || split.get() * 100.0,
                        move |v| split.set((v / 100.0).clamp(0.0, 1.0)),
                    )))
            },
        ))
}

/// Converts `[u8; 4]` RGBA to `Hsla` for NSH backgrounds.
pub(crate) fn rgba_array_hsla(c: [u8; 4]) -> Hsla {
    Rgba8 {
        r: c[0],
        g: c[1],
        b: c[2],
        a: c[3],
    }
    .to_hsla()
}

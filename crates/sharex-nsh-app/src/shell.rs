//! ShareX Main Window layout, flyout menus, Start Screen, Task List, and About dialog on NSH.

use nsh_core::{
    color::hsla,
    desktop::WindowKind,
    element::{Position, desktop::window as app_window},
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{AfterCaptureTasks, AfterUploadTasks, TaskViewMode};
use sharex_icons::app as i;
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, action_button, card, check_item, flyout_item, header_button, nav_item,
    nav_separator, section_heading, setting_switch_row, status_badge,
};

use crate::store::{AppStore, FlyoutPanel, MainView};

/// Full ShareX Main Window: 38px title/toolbar header + left navigation panel + flyout drawer +
/// right-hand workspace (Start Screen / Task List / History / Settings) + status bar.
pub(crate) fn shell(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .flex_1()
        .flex_col()
        .bg(move || t.bg_main())
        .child(header_bar(store))
        .child(
            view()
                .flex_1()
                .flex_row()
                .child(sidebar(store))
                .child(when(
                    move || store.active_flyout.get().is_some(),
                    move || flyout_drawer(store),
                ))
                .child(workspace(store)),
        )
        .child(status_bar(store))
        .child(when(
            move || store.restart_fx_active.get(),
            move || restart_fx_overlay(store),
        ))
}

fn header_bar(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .h(px(38.0))
        .flex_row()
        .items_center()
        .justify_between()
        .px_3()
        .bg(move || t.bg_toolbar())
        .border_b_1()
        .border_color(move || t.border())
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    text("ShareX")
                        .text_size(px(14.0))
                        .font_weight(FontWeight::BOLD)
                        .text_color(move || t.text()),
                )
                .child(status_badge(t, "Canary · NSH")),
        )
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(header_button(
                    t,
                    i::IMAGE,
                    move || match store.view_mode.get() {
                        TaskViewMode::ListView => "List",
                        TaskViewMode::ThumbnailView => "Thumbnails",
                    },
                    move || store.view_mode.get() == TaskViewMode::ThumbnailView,
                    move || store.toggle_view_mode(),
                ))
                .child(header_button(
                    t,
                    i::CAPTION_MOON,
                    move || if t.dark.get() { "Dark" } else { "Light" },
                    move || !t.dark.get(),
                    move || t.toggle(),
                )),
        )
}

fn sidebar(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    scroll()
        .w(px(215.0))
        .bg(move || t.bg_panel())
        .border_r_1()
        .border_color(move || t.border())
        .child(
            view()
                .p_2()
                .gap_1()
                // Group 1: Capture, Upload, Workflows, Tools
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Capture),
                    i::CAMERA,
                    true,
                    move || store.active_flyout.get() == Some(FlyoutPanel::Capture),
                    move || store.toggle_flyout(FlyoutPanel::Capture),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Upload),
                    i::UPLOAD,
                    true,
                    move || store.active_flyout.get() == Some(FlyoutPanel::Upload),
                    move || store.toggle_flyout(FlyoutPanel::Upload),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Workflows),
                    i::WORKFLOWS,
                    true,
                    move || store.active_flyout.get() == Some(FlyoutPanel::Workflows),
                    move || store.toggle_flyout(FlyoutPanel::Workflows),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Tools),
                    i::WRENCH,
                    true,
                    move || store.active_flyout.get() == Some(FlyoutPanel::Tools),
                    move || store.toggle_flyout(FlyoutPanel::Tools),
                ))
                // Group 2: After capture tasks, After upload tasks, Destinations
                .child(nav_separator(t))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_AfterCaptureTasks),
                    i::AFTER_CAPTURE_TASKS,
                    true,
                    move || store.active_flyout.get() == Some(FlyoutPanel::AfterCaptureTasks),
                    move || store.toggle_flyout(FlyoutPanel::AfterCaptureTasks),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_AfterUploadTasks),
                    i::AFTER_UPLOAD_TASKS,
                    true,
                    move || store.active_flyout.get() == Some(FlyoutPanel::AfterUploadTasks),
                    move || store.toggle_flyout(FlyoutPanel::AfterUploadTasks),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Destinations),
                    i::DESTINATIONS,
                    true,
                    move || store.active_flyout.get() == Some(FlyoutPanel::Destinations),
                    move || store.toggle_flyout(FlyoutPanel::Destinations),
                ))
                // Group 3: Settings
                .child(nav_separator(t))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_ApplicationSettings),
                    i::SETTINGS,
                    false,
                    move || store.main_view.get() == MainView::ApplicationSettings,
                    move || store.open_view(MainView::ApplicationSettings),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_TaskSettings),
                    i::SLIDERS,
                    false,
                    move || store.main_view.get() == MainView::TaskSettings,
                    move || store.open_view(MainView::TaskSettings),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_HotkeySettings),
                    i::KEYBOARD,
                    false,
                    move || store.main_view.get() == MainView::HotkeySettings,
                    move || store.open_view(MainView::HotkeySettings),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_DestinationSettings),
                    i::DESTINATION_SETTINGS,
                    false,
                    move || store.main_view.get() == MainView::DestinationSettings,
                    move || store.open_view(MainView::DestinationSettings),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_CustomUploaderSettings),
                    i::CUSTOM_UPLOADER_SETTINGS,
                    false,
                    move || store.main_view.get() == MainView::CustomUploaderSettings,
                    move || store.open_view(MainView::CustomUploaderSettings),
                ))
                // Group 4: Screenshots folder, History, Image history, Stats
                .child(nav_separator(t))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_ScreenshotsFolder),
                    i::SCREENSHOTS_FOLDER,
                    false,
                    || false,
                    move || store.open_screenshots_folder(),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_History),
                    i::HISTORY,
                    false,
                    move || store.main_view.get() == MainView::History,
                    move || store.open_view(MainView::History),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_ImageHistory),
                    i::IMAGE_HISTORY,
                    false,
                    || false,
                    move || {
                        store.view_mode.set(TaskViewMode::ThumbnailView);
                        store.open_view(MainView::History);
                    },
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Stats),
                    i::BAR_CHART,
                    false,
                    move || store.main_view.get() == MainView::Stats,
                    move || store.open_view(MainView::Stats),
                ))
                // Group 5: Debug, About
                .child(nav_separator(t))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Debug),
                    i::BUG,
                    false,
                    move || store.main_view.get() == MainView::Debug,
                    move || store.open_view(MainView::Debug),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_About),
                    i::INFO,
                    false,
                    move || store.about_open.get(),
                    move || {
                        store.active_flyout.set(None);
                        store.about_open.set(true);
                    },
                )),
        )
}

fn flyout_drawer(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .w(px(260.0))
        .p_3()
        .gap_2()
        .bg(move || t.bg_popup())
        .border_r_1()
        .border_color(move || t.border())
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Capture),
            move || {
                view()
                    .gap_1()
                    .child(section_heading(t, tr(m::MainMenuBuilder_Capture)))
                    .child(flyout_item(t, "Capture region", i::CAMERA, Some("Print"), move || {
                        store.open_region_capture();
                    }))
                    .child(flyout_item(t, "Capture fullscreen", i::MONITOR, Some("Shift+Print"), move || {
                        store.trigger_fullscreen_capture();
                    }))
                    .child(flyout_item(t, "Screen recording", i::CAMERA, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::ScreenRecorder);
                    }))
                    .child(flyout_item(t, "Scrolling capture", i::CAMERA, None, move || {
                        store.status_line.set("Scrolling capture (Wave 2)".to_owned());
                        store.active_flyout.set(None);
                    }))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::AfterCaptureTasks),
            move || {
                view()
                    .gap_1()
                    .child(section_heading(t, tr(m::MainMenuBuilder_AfterCaptureTasks)))
                    .child(check_item(
                        t,
                        "Copy image to clipboard",
                        move || {
                            store
                                .after_capture
                                .get()
                                .contains(AfterCaptureTasks::CopyImageToClipboard)
                        },
                        move || {
                            store.toggle_after_capture(AfterCaptureTasks::CopyImageToClipboard)
                        },
                    ))
                    .child(check_item(
                        t,
                        "Save image to file",
                        move || {
                            store
                                .after_capture
                                .get()
                                .contains(AfterCaptureTasks::SaveImageToFile)
                        },
                        move || store.toggle_after_capture(AfterCaptureTasks::SaveImageToFile),
                    ))
                    .child(check_item(
                        t,
                        "Open in image editor",
                        move || {
                            store
                                .after_capture
                                .get()
                                .contains(AfterCaptureTasks::AnnotateImage)
                        },
                        move || store.toggle_after_capture(AfterCaptureTasks::AnnotateImage),
                    ))
                    .child(check_item(
                        t,
                        "Upload image to host",
                        move || {
                            store
                                .after_capture
                                .get()
                                .contains(AfterCaptureTasks::UploadImageToHost)
                        },
                        move || {
                            store.toggle_after_capture(AfterCaptureTasks::UploadImageToHost)
                        },
                    ))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::AfterUploadTasks),
            move || {
                view()
                    .gap_1()
                    .child(section_heading(t, tr(m::MainMenuBuilder_AfterUploadTasks)))
                    .child(check_item(
                        t,
                        "Copy URL to clipboard",
                        move || {
                            store
                                .after_upload
                                .get()
                                .contains(AfterUploadTasks::CopyURLToClipboard)
                        },
                        move || store.toggle_after_upload(AfterUploadTasks::CopyURLToClipboard),
                    ))
                    .child(check_item(
                        t,
                        "Shorten URL",
                        move || store.after_upload.get().contains(AfterUploadTasks::UseURLShortener),
                        move || store.toggle_after_upload(AfterUploadTasks::UseURLShortener),
                    ))
                    .child(check_item(
                        t,
                        "Open URL",
                        move || store.after_upload.get().contains(AfterUploadTasks::OpenURL),
                        move || store.toggle_after_upload(AfterUploadTasks::OpenURL),
                    ))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Tools),
            move || {
                view()
                    .gap_1()
                    .child(section_heading(t, tr(m::MainMenuBuilder_Tools)))
                    .child(flyout_item(t, "Image editor", i::WRENCH, None, move || {
                        store.open_editor_sample();
                    }))
                    .child(flyout_item(t, "Photo editor", i::WRENCH, None, move || {
                        store.open_photo_editor();
                    }))
                    .child(flyout_item(t, "QR code", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::QrCode);
                    }))
                    .child(flyout_item(t, "Hash checker", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::HashChecker);
                    }))
                    .child(flyout_item(t, "Color picker", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::ColorPicker);
                    }))
                    .child(flyout_item(t, "Clipboard viewer", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::ClipboardViewer);
                    }))
                    .child(flyout_item(t, "OCR", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::Ocr);
                    }))
                    .child(flyout_item(t, "Background remover", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::BackgroundRemover);
                    }))
                    .child(flyout_item(t, "Image effects", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::ImageEffects);
                    }))
                    .child(flyout_item(t, "Image resizer", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::ImageResizer);
                    }))
                    .child(flyout_item(t, "Image converter", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::ImageConverter);
                    }))
                    .child(flyout_item(t, "Image studio (Combine/Split/ICO)", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::ImageStudio);
                    }))
                    .child(flyout_item(t, "Directory indexer", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::DirectoryIndexer);
                    }))
                    .child(flyout_item(t, "Metadata viewer", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::MetadataViewer);
                    }))
                    .child(flyout_item(t, "System, Monitor & Video tools", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::SystemAndVideo);
                    }))
                    .child(flyout_item(t, tr(m::AboutWindow_PreviewUpdateEffect), i::INFO, None, move || {
                        store.trigger_restart_fx_preview();
                    }))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Upload),
            move || {
                view()
                    .gap_1()
                    .child(section_heading(t, tr(m::MainMenuBuilder_Upload)))
                    .child(flyout_item(t, "Upload latest capture", i::UPLOAD, None, move || {
                        crate::uploaders_views::upload_latest_capture(store);
                    }))
                    .child(flyout_item(t, "Upload clipboard text", i::UPLOAD, None, move || {
                        crate::uploaders_views::upload_clipboard_text(store);
                    }))
                    .child(flyout_item(t, "Shorten clipboard URL", i::UPLOAD, None, move || {
                        crate::uploaders_views::shorten_clipboard_url(store);
                    }))
                    .child(flyout_item(
                        t,
                        tr(m::MainMenuBuilder_CustomUploaderSettings),
                        i::CUSTOM_UPLOADER_SETTINGS,
                        None,
                        move || store.open_view(MainView::CustomUploaderSettings),
                    ))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Workflows),
            move || {
                view()
                    .gap_1()
                    .child(section_heading(t, tr(m::MainMenuBuilder_Workflows)))
                    .child(flyout_item(t, "Region -> Annotate", i::CAMERA, None, move || {
                        store
                            .after_capture
                            .update(|f| f.set(AfterCaptureTasks::AnnotateImage, true));
                        store.open_region_capture();
                    }))
                    .child(flyout_item(t, "Fullscreen -> Save & Copy", i::MONITOR, None, move || {
                        store.after_capture.update(|f| {
                            f.set(AfterCaptureTasks::SaveImageToFile, true);
                            f.set(AfterCaptureTasks::CopyImageToClipboard, true);
                        });
                        store.trigger_fullscreen_capture();
                    }))
                    .child(flyout_item(t, "Capture -> OCR", i::WRENCH, None, move || {
                        store.open_tool(crate::tools_views::ActiveTool::Ocr);
                    }))
                    .child(flyout_item(t, "Configure hotkeys...", i::KEYBOARD, None, move || {
                        store.open_view(MainView::HotkeySettings);
                    }))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Destinations),
            move || {
                view()
                    .gap_2()
                    .child(section_heading(t, tr(m::MainMenuBuilder_Destinations)))
                    .child(
                        text(move || {
                            format!(
                                "Image: {}\nText: {}\nFile: {}\nShortener: {}",
                                store.image_dest.get(),
                                store.text_dest.get(),
                                store.file_dest.get(),
                                store.shortener_dest.get(),
                            )
                        })
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                    )
                    .child(flyout_item(
                        t,
                        tr(m::MainMenuBuilder_DestinationSettings),
                        i::DESTINATION_SETTINGS,
                        None,
                        move || store.open_view(MainView::DestinationSettings),
                    ))
                    .child(flyout_item(
                        t,
                        tr(m::MainMenuBuilder_CustomUploaderSettings),
                        i::CUSTOM_UPLOADER_SETTINGS,
                        None,
                        move || store.open_view(MainView::CustomUploaderSettings),
                    ))
            },
        ))
}

fn workspace(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .p_5()
        .gap_4()
        .child(when(
            move || store.main_view.get() == MainView::Tasks,
            move || tasks_workspace(store),
        ))
        .child(when(
            move || store.main_view.get() == MainView::History,
            move || history_page(store),
        ))
        .child(when(
            move || store.main_view.get() == MainView::ApplicationSettings,
            move || settings_page(store),
        ))
        .child(when(
            move || store.main_view.get() == MainView::TaskSettings,
            move || crate::settings_views::task_settings_view(store),
        ))
        .child(when(
            move || store.main_view.get() == MainView::HotkeySettings,
            move || crate::settings_views::hotkey_settings_view(store),
        ))
        .child(when(
            move || store.main_view.get() == MainView::DestinationSettings,
            move || crate::settings_views::destination_settings_view(store),
        ))
        .child(when(
            move || store.main_view.get() == MainView::Tools,
            move || crate::tools_views::tools_workspace(store.theme, store.active_tool),
        ))
        .child(when(
            move || store.main_view.get() == MainView::Stats,
            move || sharex_nsh_history::stats_panel(store.theme, store.history_items),
        ))
        .child(when(
            move || store.main_view.get() == MainView::Debug,
            move || crate::settings_views::debug_view(store),
        ))
        .child(when(
            move || store.main_view.get() == MainView::CustomUploaderSettings,
            move || crate::uploaders_views::custom_uploader_settings_view(store),
        ))
}

fn tasks_workspace(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .gap_4()
        .child(when(
            move || store.entry_count() == 0,
            move || start_screen(store),
        ))
        .child(when(
            move || store.entry_count() > 0,
            move || task_list_panel(store),
        ))
}

/// ShareX Start Screen shown when the task list is empty (`start_screen.rs`).
fn start_screen(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_4()
        .child(
            text("ShareX Canary")
                .text_size(px(26.0))
                .font_weight(FontWeight::BOLD)
                .text_color(move || t.text()),
        )
        .child(
            text("Press Print Screen to capture a region, or pick a quick action below.")
                .text_size(px(13.0))
                .text_color(move || t.text_secondary()),
        )
        .child(
            view()
                .flex_row()
                .gap_3()
                .child(action_button(t, "Capture Region (Print)", ActionVariant::Primary, move || {
                    store.open_region_capture();
                }))
                .child(action_button(
                    t,
                    "Capture Fullscreen (Shift+Print)",
                    ActionVariant::Secondary,
                    move || store.trigger_fullscreen_capture(),
                )),
        )
}

fn task_list_panel(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .flex_1()
        .gap_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(t, "Recent Tasks"))
                .child(
                    text(move || format!("{} items", store.entry_count()))
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                ),
        )
        .child(card(t).flex_1().child(history_list(store)))
}

fn history_page(store: AppStore) -> impl IntoElement {
    sharex_nsh_history::history_panel(
        store.theme,
        store.history_items,
        move |id| store.toggle_history_favorite(id),
        move |id| store.delete_history_item(id),
    )
}

fn history_list(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    list(
        move || store.entry_count(),
        move |at: Position| {
            let item = computed(move || store.entry_at(at.index()));
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .py_2()
                .px_3()
                .border_b_1()
                .border_color(move || t.separator())
                .child(
                    text(move || item.get().map(|e| e.label).unwrap_or_default())
                        .text_size(px(13.0))
                        .text_color(move || t.text()),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .child(
                            text(move || item.get().map(|e| e.dimensions).unwrap_or_default())
                                .text_size(px(12.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(
                            text(move || item.get().map(|e| e.status).unwrap_or_default())
                                .text_size(px(12.0))
                                .text_color(move || t.status_success()),
                        ),
                )
        },
    )
    .keys(move || store.entry_ids())
    .estimated_item_size(px(38.0))
    .flex_1()
}

fn settings_page(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .flex_1()
        .gap_4()
        .child(section_heading(t, tr(m::MainMenuBuilder_ApplicationSettings)))
        .child(
            card(t)
                .child(setting_switch_row(
                    t,
                    "Dark theme",
                    "Use ShareX Dark palette (toggleable from the title bar too).",
                    move || t.dark.get(),
                    move |v| t.dark.set(v),
                ))
                .child(setting_switch_row(
                    t,
                    "Copy image to clipboard",
                    "After capture: place new captures onto the system clipboard.",
                    move || {
                        store
                            .after_capture
                            .get()
                            .contains(AfterCaptureTasks::CopyImageToClipboard)
                    },
                    move |_| store.toggle_after_capture(AfterCaptureTasks::CopyImageToClipboard),
                ))
                .child(setting_switch_row(
                    t,
                    "Save image to file",
                    "After capture: write PNG files to the ShareX screenshots folder.",
                    move || {
                        store
                            .after_capture
                            .get()
                            .contains(AfterCaptureTasks::SaveImageToFile)
                    },
                    move |_| store.toggle_after_capture(AfterCaptureTasks::SaveImageToFile),
                )),
        )
}

fn status_bar(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .flex_row()
        .items_center()
        .justify_between()
        .px_3()
        .py_1()
        .bg(move || t.bg_toolbar())
        .border_t_1()
        .border_color(move || t.border())
        .child(
            text(move || store.status_line.get())
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
        .child(
            text(format!("v{} · NSH", env!("CARGO_PKG_VERSION")))
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}

/// ShareX About Window (`about_window.rs`: 300px side panel + Team & Links).
pub(crate) fn about_dialog(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    app_window()
        .id("about")
        .kind(WindowKind::Dialog)
        .parent("main")
        .default_size(size(px(760.0), px(460.0)))
        .title(tr(m::AboutWindow_Title))
        .open(move || store.about_open.get())
        .on_open_change(move |change| {
            if !change.open {
                store.about_open.set(false);
            }
        })
        .content(move || {
            view()
                .flex_1()
                .flex_row()
                .bg(move || t.bg_main())
                .child(
                    // Left 300px side panel matching `AboutPanel`
                    view()
                        .w(px(300.0))
                        .p_6()
                        .gap_4()
                        .items_center()
                        .bg(move || t.bg_panel())
                        .border_r_1()
                        .border_color(move || t.border())
                        .child(
                            text("ShareX")
                                .text_size(px(38.0))
                                .font_weight(FontWeight::BOLD)
                                .text_color(move || t.text()),
                        )
                        .child(
                            text(format!("ShareX {} Canary (NSH)", env!("CARGO_PKG_VERSION")))
                                .text_size(px(15.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(
                            text(move || store.update_status.get())
                                .text_size(px(12.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(action_button(
                            t,
                            "Check for Updates",
                            ActionVariant::Secondary,
                            move || store.check_updates(),
                        ))
                        .child(when(
                            move || store.update_ready_version.get().is_some(),
                            move || {
                                action_button(
                                    t,
                                    move || {
                                        format!(
                                            "Install & Restart ({})",
                                            store.update_ready_version.get().unwrap_or_default()
                                        )
                                    },
                                    ActionVariant::Primary,
                                    move || store.install_and_restart_update(),
                                )
                            },
                        ))
                        .child(action_button(
                            t,
                            tr(m::AboutWindow_PreviewUpdateEffect),
                            ActionVariant::Primary,
                            move || store.trigger_restart_fx_preview(),
                        ))
                        .child(view().flex_1())
                        .child(
                            text(tr(m::AboutWindow_Copyright))
                                .text_size(px(11.0))
                                .text_color(move || t.text_secondary()),
                        ),
                )
                .child(
                    // Right panel: Team & Links
                    view()
                        .flex_1()
                        .p_6()
                        .gap_4()
                        .child(section_heading(t, tr(m::AboutWindow_Team)))
                        .child(text("Jaex · McoreD").text_color(move || t.link()))
                        .child(section_heading(t, tr(m::AboutWindow_Links)))
                        .child(
                            text("https://getsharex.com · https://github.com/ShareX/ShareX-Canary")
                                .text_size(px(13.0))
                                .text_color(move || t.link()),
                        )
                        .child(view().flex_1())
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .child(action_button(t, "Close", ActionVariant::Secondary, move || {
                                    store.about_open.set(false);
                                })),
                        ),
                )
        })
}

fn restart_fx_overlay(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .bg(hsla(0.0, 0.0, 0.05, 0.78))
        .child(
            card(t)
                .items_center()
                .child(
                    text(tr(m::UpdateMessageWindow_RestartToUpdate))
                        .text_size(px(18.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || t.text()),
                )
                .child(
                    text("Optical Aperture & Prism Shutter Preview (NSH)")
                        .text_size(px(12.0))
                        .text_color(move || t.text_secondary()),
                )
                .child(action_button(t, "Dismiss Preview", ActionVariant::Primary, move || {
                    store.restart_fx_active.set(false);
                })),
        )
}

//! ShareX Main Window layout, flyout menus, Start Screen, Task List, and About panel on NSH.

use nsh_base::button;
use nsh_core::{
    color::hsla,
    desktop::WindowKind,
    element::desktop::window as app_window,
    geometry::{px, size},
    prelude::*,
};
use sharex_core::{AfterCaptureTasks, AfterUploadTasks, HotkeyType, TaskViewMode};
use sharex_icons::app as i;
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{
    ActionVariant, ShareXTheme, action_button, card, flyout_item, header_button, nav_item,
    nav_separator, section_heading, status_badge,
};

#[path = "flyout_controls.rs"]
mod flyout_controls;

use crate::destinations_menu::{menu_sections, pick_menu_destination};
use crate::store::{AppStore, CaptureSubmenu, FlyoutPanel, MainView};
use crate::tools_views::ActiveTool;
use flyout_controls::{
    flyout_action, flyout_check_item, flyout_radio_item, flyout_submenu_row, tool_grid_cell,
};

/// Full ShareX Main Window: 38px title/toolbar header + left navigation panel + flyout drawer +
/// right-hand workspace (Start Screen / Task List / History / Settings) + status bar.
pub(crate) fn shell(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    // Let the focused editor see Escape after the shell has dismissed any flyout.
    nsh_core::element::on_key_with(
        "escape",
        nsh_core::element::KeyOptions {
            pass_through: true,
            ..Default::default()
        },
        move |_| {
            if store.active_flyout.get_untracked().is_some() {
                store.active_flyout.set(None);
                store.capture_submenu.set(None);
            }
        },
    );
    view()
        .flex_1()
        .flex_col()
        .relative()
        .bg(move || t.bg_main())
        .on_file_drag_enter(move |e: &FileDragEvent| {
            let kind = if !e.uris.is_empty() {
                crate::store::DropKind::Files
            } else {
                crate::store::DropKind::Text
            };
            store.drop_overlay_kind.set(Some(kind));
        })
        .on_file_drag_leave(move || {
            store.drop_overlay_kind.set(None);
        })
        .on_file_drop(move |e: &FileDropEvent| {
            store.drop_overlay_kind.set(None);
            let paths: Vec<std::path::PathBuf> = e
                .uris
                .iter()
                .filter_map(|u| {
                    let s = u.strip_prefix("file://").unwrap_or(u.as_str());
                    Some(std::path::PathBuf::from(s))
                })
                .collect();
            store.upload_dropped_paths(paths, e.links.clone());
        })
        .on_key_down(move |e: &KeyEvent| {
            if e.key == "Escape" && store.active_flyout.get_untracked().is_some() {
                store.active_flyout.set(None);
                store.capture_submenu.set(None);
                return;
            }
            let ctrl = e.modifiers.ctrl || e.modifiers.cmd;
            let shift = e.modifiers.shift;
            let alt = e.modifiers.alt;
            if crate::main_task_menu::is_menu_key(&e.key, shift) {
                let sel = store.selected_entries();
                let nodes = crate::main_task_menu::build_nodes_for_store(store, &sel);
                let items = crate::main_task_menu::nodes_to_menu_items(store, nodes, sel);
                let _ = nsh_core::element::desktop::popup_menu(items);
                return;
            }
            if let Some(cmd) = crate::main_task_menu::shortcut(&e.key, ctrl, shift, alt) {
                let sel = store.selected_entries();
                let mut parser = sharex_core::name_parser::NameParser::new(
                    sharex_core::name_parser::NameParserType::Default,
                );
                crate::main_task_menu::run_command(store, cmd, &sel, &mut parser);
            }
        })
        .child(header_bar(store))
        .child(
            view()
                .flex_1()
                .min_h(px(0.0))
                .flex_row()
                .relative()
                .child(sidebar(store))
                .child(workspace(store))
                .child(when(
                    move || store.active_flyout.get().is_some(),
                    move || flyout_drawer(store),
                )),
        )
        .child(status_bar(store))
        .child(crate::main_tasks_view::drop_overlay(store))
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
                .child(header_update_pill(store))
                .child(header_button(
                    t,
                    i::IMAGE,
                    move || {
                        let _ = t.language.get();
                        match store.view_mode.get() {
                            TaskViewMode::ListView => {
                                tr(sharex_l10n::uploaders::DestinationSettings_Field_List)
                            }
                            TaskViewMode::ThumbnailView => {
                                tr(sharex_l10n::tools::VideoThumbnailerWindow_Thumbnails)
                            }
                        }
                    },
                    move || store.view_mode.get() == TaskViewMode::ThumbnailView,
                    move || store.toggle_view_mode(),
                ))
                .child(header_button(
                    t,
                    i::CAPTION_MOON,
                    move || {
                        let _ = t.language.get();
                        tr(if t.dark.get() {
                            m::ApplicationSettingsWindow_Dark
                        } else {
                            m::ApplicationSettingsWindow_Light
                        })
                    },
                    move || !t.dark.get(),
                    move || t.toggle(),
                )),
        )
}

/// Chrome-style top-right update pill in the main window header: stays hidden while idle,
/// checking, or downloading, and surfaces a one-click "Restart to update" pill as soon as a
/// background update is staged and ready.
fn header_update_pill(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    dynamic(move || {
        let _ = t.language.get();
        match store.update_ui_state.get() {
            crate::store::UpdateUiState::ReadyToRestart { is_installer, .. } => {
                let label = if is_installer {
                    tr(m::UpdateMessageWindow_InstallUpdate)
                } else {
                    tr(m::AboutWindow_RestartToUpdate)
                };
                button()
                    .test_id("header-update-btn")
                    .on_press(move || store.install_and_restart_update())
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .h(px(26.0))
                    .px_3()
                    .rounded(px(13.0))
                    .bg(move || t.accent())
                    .border_1()
                    .border_color(move || t.accent_border())
                    .active(|s| s.opacity(0.78))
                    .child(
                        view()
                            .text_color(move || t.accent_fg())
                            .child(sharex_nsh_ui::icon(i::REFRESH, 13.0)),
                    )
                    .child(
                        text(label)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || t.accent_fg()),
                    )
                    .into_element()
            }
            crate::store::UpdateUiState::Applying { is_installer, .. } => {
                let label = if is_installer {
                    tr(m::UpdateMessageWindow_InstallUpdate)
                } else {
                    tr(m::AboutWindow_RestartToUpdate)
                };
                view()
                    .test_id("header-update-btn")
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .h(px(26.0))
                    .px_3()
                    .rounded(px(13.0))
                    .bg(move || t.accent())
                    .border_1()
                    .border_color(move || t.accent_border())
                    .opacity(0.65)
                    .child(
                        view()
                            .text_color(move || t.accent_fg())
                            .child(sharex_nsh_ui::icon(i::REFRESH, 13.0)),
                    )
                    .child(
                        text(label)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(move || t.accent_fg()),
                    )
                    .into_element()
            }
            crate::store::UpdateUiState::AvailableNotifyOnly { .. } => button()
                .test_id("header-update-btn")
                .on_press(move || store.update_dialog_open.set(true))
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(26.0))
                .px_3()
                .rounded(px(13.0))
                .bg(move || t.control_bg())
                .border_1()
                .border_color(move || t.control_border())
                .active(|s| s.opacity(0.78))
                .child(
                    view()
                        .text_color(move || t.text())
                        .child(sharex_nsh_ui::icon(i::DOWNLOAD, 13.0)),
                )
                .child(
                    text(tr(m::AboutWindow_NewVersionAvailable))
                        .text_size(px(12.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || t.text()),
                )
                .into_element(),
            _ => view().into_element(),
        }
    })
}

fn sidebar(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    scroll()
        .w(px(236.0))
        .flex_shrink_0()
        .h_full()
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
                .child(when(
                    move || !store.disable_upload.get(),
                    move || {
                        nav_item(
                            t,
                            tr(m::MainMenuBuilder_Upload),
                            i::UPLOAD,
                            true,
                            move || store.active_flyout.get() == Some(FlyoutPanel::Upload),
                            move || store.toggle_flyout(FlyoutPanel::Upload),
                        )
                    },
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
                .child(when(
                    move || !store.disable_upload.get(),
                    move || {
                        view()
                            .gap_1()
                            .child(nav_item(
                                t,
                                tr(m::MainMenuBuilder_AfterUploadTasks),
                                i::AFTER_UPLOAD_TASKS,
                                true,
                                move || {
                                    store.active_flyout.get() == Some(FlyoutPanel::AfterUploadTasks)
                                },
                                move || store.toggle_flyout(FlyoutPanel::AfterUploadTasks),
                            ))
                            .child(nav_item(
                                t,
                                tr(m::MainMenuBuilder_Destinations),
                                i::DESTINATIONS,
                                true,
                                move || {
                                    store.active_flyout.get() == Some(FlyoutPanel::Destinations)
                                },
                                move || store.toggle_flyout(FlyoutPanel::Destinations),
                            ))
                    },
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
                // Group 4: Screenshots folder, History, Stats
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
                    move || store.main_view.get() == MainView::Tasks,
                    move || {
                        store.open_view(MainView::Tasks);
                        store.restore_history_view();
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
                // Group 5: Debug, Donate, Follow ShareX, Discord, About
                .child(nav_separator(t))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Debug),
                    i::BUG,
                    true,
                    move || store.active_flyout.get() == Some(FlyoutPanel::Debug),
                    move || store.toggle_flyout(FlyoutPanel::Debug),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Donate),
                    i::HEART,
                    false,
                    || false,
                    move || store.open_external_url("https://getsharex.com/donate"),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_FollowShareX),
                    i::FOLLOW,
                    false,
                    || false,
                    move || store.open_external_url("https://x.com/ShareX"),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_Discord),
                    i::DISCORD,
                    false,
                    || false,
                    move || store.open_external_url("https://discord.gg/ShareX"),
                ))
                .child(nav_item(
                    t,
                    tr(m::MainMenuBuilder_About),
                    i::INFO,
                    false,
                    move || store.main_view.get() == MainView::About,
                    move || store.open_about(),
                )),
        )
}

fn flyout_drawer(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .absolute()
        .left(px(236.0))
        .top_0()
        .bottom_0()
        .p_3()
        .gap_2()
        .bg(move || t.bg_popup())
        .border_r_1()
        .border_color(move || t.border())
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Capture),
            move || view().w(px(280.0)).flex_1().child(capture_flyout(store)),
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Upload),
            move || view().w(px(280.0)).flex_1().child(upload_flyout(store)),
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::AfterCaptureTasks),
            move || {
                view()
                    .w(px(290.0))
                    .flex_1()
                    .child(after_capture_flyout(store))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::AfterUploadTasks),
            move || {
                view()
                    .w(px(280.0))
                    .flex_1()
                    .child(after_upload_flyout(store))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Tools),
            move || view().w(px(540.0)).flex_1().child(tools_flyout(store)),
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Workflows),
            move || view().w(px(280.0)).flex_1().child(workflows_flyout(store)),
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Destinations),
            move || {
                view()
                    .w(px(360.0))
                    .min_w_0()
                    .flex_1()
                    .child(destinations_flyout(store))
            },
        ))
        .child(when(
            move || store.active_flyout.get() == Some(FlyoutPanel::Debug),
            move || view().w(px(280.0)).flex_1().child(debug_flyout(store)),
        ))
}

fn toggle_capture_submenu(store: AppStore, sub: CaptureSubmenu) {
    store.capture_submenu.update(|cur| {
        *cur = if *cur == Some(sub) { None } else { Some(sub) };
    });
}

/// `MainMenuBuilder.Capture`: every GPUI Capture item (Fullscreen, Window list, Monitor list,
/// Region, Region Transparent, Last region, Screen recording/GIF, Scrolling capture, Auto capture,
/// Show cursor, Screenshot delay).
fn capture_flyout(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let delay_label = move || {
        let formatted = sharex_core::locale::decimal_up_to(store.screenshot_delay.get(), 1);
        tr(m::ScreenshotDelay0S).replace("{0}", &formatted)
    };
    let items = view()
        .gap_1()
        .child(flyout_action(
            t,
            tr(m::MainMenuBuilder_Fullscreen),
            i::FULLSCREEN,
            None,
            true,
            move || store.trigger_fullscreen_capture(),
        ))
        .child(flyout_submenu_row(
            t,
            tr(m::MainMenuBuilder_Window),
            i::WINDOW,
            move || store.capture_submenu.get() == Some(CaptureSubmenu::Window),
            move || toggle_capture_submenu(store, CaptureSubmenu::Window),
        ))
        .child(when(
            move || store.capture_submenu.get() == Some(CaptureSubmenu::Window),
            move || capture_window_submenu(store),
        ))
        .child(flyout_submenu_row(
            t,
            tr(m::MainMenuBuilder_Monitor),
            i::MONITOR,
            move || store.capture_submenu.get() == Some(CaptureSubmenu::Monitor),
            move || toggle_capture_submenu(store, CaptureSubmenu::Monitor),
        ))
        .child(when(
            move || store.capture_submenu.get() == Some(CaptureSubmenu::Monitor),
            move || capture_monitor_submenu(store),
        ))
        .child(flyout_action(
            t,
            tr(m::MainMenuBuilder_Region),
            i::REGION,
            None,
            true,
            move || store.open_region_capture(),
        ))
        .child(flyout_action(
            t,
            tr(m::MainMenuBuilder_RegionTransparent),
            i::REGION_TRANSPARENT,
            None,
            true,
            move || {
                store.open_transparent_region_capture_with_task(store.default_task_settings());
            },
        ))
        .child(flyout_action(
            t,
            tr(m::MainMenuBuilder_LastRegion),
            i::LAST_REGION,
            None,
            true,
            move || store.capture_last_region(),
        ))
        .child(flyout_action(
            t,
            tr(m::MainMenuBuilder_ScreenRecording),
            i::SCREEN_RECORDING,
            None,
            true,
            move || crate::screen_recording::start_screen_recording_flow(store, false),
        ))
        .child(flyout_action(
            t,
            tr(m::MainMenuBuilder_ScreenRecordingGif),
            i::FILM,
            None,
            true,
            move || crate::screen_recording::start_screen_recording_flow(store, true),
        ))
        .child(flyout_action(
            t,
            tr(m::MainMenuBuilder_ScrollingCapture),
            i::SCROLLING_CAPTURE,
            None,
            true,
            move || store.open_tool(ActiveTool::ScrollingCapture),
        ))
        .child(flyout_action(
            t,
            tr(m::MainMenuBuilder_AutoCapture),
            i::AUTO_CAPTURE,
            None,
            true,
            move || store.open_tool(ActiveTool::AutoCapture),
        ))
        .child(nav_separator(t))
        .child(flyout_check_item(
            t,
            tr(m::MainMenuBuilder_ShowCursor),
            i::POINTER,
            move || store.show_cursor.get(),
            true,
            move || store.toggle_show_cursor(),
        ))
        .child(flyout_submenu_row(
            t,
            delay_label,
            i::TIMER,
            move || store.capture_submenu.get() == Some(CaptureSubmenu::Delay),
            move || toggle_capture_submenu(store, CaptureSubmenu::Delay),
        ))
        .child(when(
            move || store.capture_submenu.get() == Some(CaptureSubmenu::Delay),
            move || capture_delay_submenu(store),
        ));
    view()
        .flex_1()
        .gap_1()
        .child(section_heading(t, tr(m::MainMenuBuilder_Capture)))
        .child(scroll().flex_1().child(items))
}

fn capture_window_submenu(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let windows = if crate::store_settings::headless() {
        Vec::new()
    } else {
        sharex_capture::visible_windows()
    };
    let mut list = view().gap_1().pl_3();
    if windows.is_empty() {
        return list.child(flyout_action(
            t,
            tr(m::MainMenuBuilder_NoWindowsFound),
            i::WINDOW,
            None,
            false,
            || {},
        ));
    }
    for w in windows {
        let title = if w.title.chars().count() > 50 {
            format!("{}...", w.title.chars().take(50).collect::<String>())
        } else {
            w.title
        };
        let handle = w.handle;
        list = list.child(flyout_action(t, title, i::WINDOW, None, true, move || {
            store.capture_window(handle);
        }));
    }
    list
}

fn capture_monitor_submenu(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let monitors = if crate::store_settings::headless() {
        Vec::new()
    } else {
        sharex_capture::monitors().unwrap_or_default()
    };
    let mut list = view().gap_1().pl_3();
    if monitors.is_empty() {
        return list.child(flyout_action(
            t,
            format!("1. {}", tr(m::MainMenuBuilder_Monitor)),
            i::MONITOR,
            None,
            true,
            move || store.capture_monitor(0),
        ));
    }
    for (index, mon) in monitors.iter().enumerate() {
        let label = format!("{}. {}x{}", index + 1, mon.bounds.width, mon.bounds.height);
        list = list.child(flyout_action(t, label, i::MONITOR, None, true, move || {
            store.capture_monitor(index);
        }));
    }
    list
}

fn capture_delay_submenu(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let mut list = view().gap_1().pl_3();
    for d in 0..6 {
        let icon_key = if d == 0 { i::TIMER_OFF } else { i::TIMER };
        let label = tr(m::ScreenshotDelay0S).replace("{0}", &d.to_string());
        list = list.child(flyout_radio_item(
            t,
            label,
            Some(icon_key),
            move || (store.screenshot_delay.get() - d as f64).abs() < 0.01,
            move || store.set_screenshot_delay(d as f64),
        ));
    }
    list.child(nav_separator(t)).child(flyout_check_item(
        t,
        tr(m::MainMenuBuilder_ScreenshotDelayJustOnce),
        i::TIMER,
        move || store.screenshot_delay_just_once.get(),
        true,
        move || store.toggle_screenshot_delay_just_once(),
    ))
}

/// `MainMenuBuilder.Upload`: all 7 GPUI upload menu items.
fn upload_flyout(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .flex_1()
        .gap_1()
        .child(section_heading(t, tr(m::MainMenuBuilder_Upload)))
        .child(
            scroll().flex_1().child(
                view()
                    .gap_1()
                    .child(flyout_action(
                        t,
                        tr(m::MainMenuBuilder_UploadFile),
                        i::FILE_UPLOAD,
                        None,
                        true,
                        move || store.upload_file_dialog(),
                    ))
                    .child(flyout_action(
                        t,
                        tr(m::MainMenuBuilder_UploadFolder),
                        i::FOLDER_UPLOAD,
                        None,
                        true,
                        move || {
                            crate::flow_upload_dialogs::open_upload_folder_dialog(
                                store,
                                store.default_task_settings(),
                            );
                        },
                    ))
                    .child(flyout_action(
                        t,
                        tr(m::MainMenuBuilder_UploadClipboard),
                        i::UPLOAD_CLIPBOARD,
                        None,
                        true,
                        move || {
                            crate::flow_upload_dialogs::open_clipboard_upload_dialog(
                                store,
                                store.default_task_settings(),
                            );
                        },
                    ))
                    .child(flyout_action(
                        t,
                        tr(m::MainMenuBuilder_UploadText),
                        i::FILE_TEXT,
                        None,
                        true,
                        move || {
                            crate::flow_upload_dialogs::open_text_upload_dialog(
                                store,
                                store.default_task_settings(),
                                None,
                            );
                        },
                    ))
                    .child(flyout_action(
                        t,
                        tr(m::MainMenuBuilder_UploadUrl),
                        i::LINK,
                        None,
                        true,
                        move || {
                            crate::flow_upload_dialogs::open_url_upload_dialog(
                                store,
                                store.default_task_settings(),
                            );
                        },
                    ))
                    .child(flyout_action(
                        t,
                        tr(m::MainMenuBuilder_DragAndDropUpload),
                        i::DRAG_DROP_UPLOAD,
                        None,
                        true,
                        move || {
                            crate::flow_upload_dialogs::open_drag_drop_upload(store, None);
                        },
                    ))
                    .child(flyout_action(
                        t,
                        tr(m::MainMenuBuilder_ShortenUrl),
                        i::SHORT_LINK,
                        None,
                        true,
                        move || {
                            crate::flow_upload_dialogs::open_shorten_url_dialog(
                                store,
                                store.default_task_settings(),
                            );
                        },
                    )),
            ),
        )
}

/// Icon mapping matching `menus.rs::after_capture_icon`.
fn after_capture_icon(flag: AfterCaptureTasks) -> &'static str {
    let table: [(AfterCaptureTasks, &'static str); 23] = [
        (AfterCaptureTasks::ShowQuickTaskMenu, i::MENU),
        (AfterCaptureTasks::ShowAfterCaptureWindow, i::WINDOW),
        (AfterCaptureTasks::BeautifyImage, i::IMAGE_BEAUTIFIER),
        (AfterCaptureTasks::AddImageEffects, i::MAGIC_WAND),
        (AfterCaptureTasks::AnnotateImage, i::IMAGE_EDITOR),
        (AfterCaptureTasks::OpenInPhotoEditor, i::LAYERS),
        (AfterCaptureTasks::CopyImageToClipboard, i::CLIPBOARD_IMAGE),
        (AfterCaptureTasks::PinToScreen, i::PIN),
        (AfterCaptureTasks::SendImageToPrinter, i::PRINTER),
        (AfterCaptureTasks::SaveImageToFile, i::SAVE),
        (AfterCaptureTasks::SaveImageToFileWithDialog, i::SAVE_AS),
        (
            AfterCaptureTasks::SaveThumbnailImageToFile,
            i::IMAGE_DOWNLOAD,
        ),
        (AfterCaptureTasks::PerformActions, i::TERMINAL),
        (AfterCaptureTasks::CopyFileToClipboard, i::CLIPBOARD_COPY),
        (
            AfterCaptureTasks::CopyFilePathToClipboard,
            i::CLIPBOARD_LIST,
        ),
        (
            AfterCaptureTasks::CopyFolderPathToClipboard,
            i::FOLDER_BOOKMARK,
        ),
        (AfterCaptureTasks::ShowInExplorer, i::FOLDER_OPEN),
        (AfterCaptureTasks::AnalyzeImage, i::ROBOT),
        (AfterCaptureTasks::ScanQRCode, i::QR_CODE),
        (AfterCaptureTasks::DoOCR, i::TEXT_RECOGNITION),
        (AfterCaptureTasks::ShowBeforeUploadWindow, i::WINDOW),
        (AfterCaptureTasks::UploadImageToHost, i::CLOUD_UPLOAD),
        (AfterCaptureTasks::DeleteFile, i::TRASH),
    ];
    table
        .iter()
        .find(|(f, _)| *f == flag)
        .map(|(_, key)| *key)
        .unwrap_or(i::CIRCLE)
}

/// `MainMenuBuilder.AfterCaptureTasks`: all 23 flags with descriptions, icons, and the Image effect presets submenu.
fn after_capture_flyout(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let uploads = !store.disable_upload.get_untracked();
    let mut items = view().gap_1();
    for &(flag, _) in AfterCaptureTasks::ALL {
        if !uploads
            && (flag == AfterCaptureTasks::ShowBeforeUploadWindow
                || flag == AfterCaptureTasks::UploadImageToHost)
        {
            continue;
        }
        let label = sharex_core::text::after_capture_task_description(flag);
        let icon_key = after_capture_icon(flag);
        if flag == AfterCaptureTasks::AddImageEffects {
            items = items
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .child(view().flex_1().child(flyout_check_item(
                            t,
                            label,
                            icon_key,
                            move || store.after_capture.get().contains(flag),
                            true,
                            move || store.toggle_after_capture(flag),
                        )))
                        .child(
                            button()
                                .on_press(move || {
                                    store
                                        .after_capture_presets_open
                                        .update(|open| *open = !*open);
                                })
                                .size(px(28.0))
                                .rounded(px(4.0))
                                .items_center()
                                .justify_center()
                                .bg(move || {
                                    if store.after_capture_presets_open.get() {
                                        t.control_bg_hover()
                                    } else {
                                        Hsla::transparent_black()
                                    }
                                })
                                .child(
                                    view()
                                        .text_color(move || t.text_secondary())
                                        .child(sharex_nsh_ui::icon(i::CHEVRON_RIGHT, 12.0)),
                                ),
                        ),
                )
                .child(when(
                    move || store.after_capture_presets_open.get(),
                    move || image_effect_preset_submenu(store),
                ));
        } else {
            items = items.child(flyout_check_item(
                t,
                label,
                icon_key,
                move || store.after_capture.get().contains(flag),
                true,
                move || store.toggle_after_capture(flag),
            ));
        }
    }
    view()
        .flex_1()
        .gap_1()
        .child(section_heading(t, tr(m::MainMenuBuilder_AfterCaptureTasks)))
        .child(scroll().flex_1().child(items))
}

fn image_effect_preset_submenu(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let presets = store.image_effect_presets.get_untracked();
    let mut list = view().gap_1().pl_4();
    if presets.is_empty() {
        return list.child(flyout_action(
            t,
            tr(m::MainMenuBuilder_NoImageEffectPresets),
            i::MAGIC_WAND,
            None,
            false,
            || {},
        ));
    }
    for (index, name) in presets.into_iter().enumerate() {
        list = list.child(flyout_radio_item(
            t,
            name,
            None,
            move || store.selected_image_effect_preset.get() == index as i32,
            move || store.select_image_effect_preset(index as i32),
        ));
    }
    list
}

/// Icon mapping matching `menus.rs::after_upload_icon`.
fn after_upload_icon(flag: AfterUploadTasks) -> &'static str {
    match AfterUploadTasks::name_of(flag) {
        "ShowAfterUploadWindow" => i::WINDOW,
        "UseURLShortener" => i::SHORT_LINK,
        "ShareURL" => i::SHARE,
        "CopyURLToClipboard" => i::CLIPBOARD_LINK,
        "OpenURL" => i::EXTERNAL_LINK,
        "ShowQRCode" => i::QR_CODE,
        _ => i::CIRCLE,
    }
}

/// `MainMenuBuilder.AfterUploadTasks`: all 6 flags with descriptions and icons.
fn after_upload_flyout(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let mut items = view().gap_1();
    for &(flag, _) in AfterUploadTasks::ALL {
        items = items.child(flyout_check_item(
            t,
            sharex_core::text::after_upload_task_description(flag),
            after_upload_icon(flag),
            move || store.after_upload.get().contains(flag),
            true,
            move || store.toggle_after_upload(flag),
        ));
    }
    view()
        .flex_1()
        .gap_1()
        .child(section_heading(t, tr(m::MainMenuBuilder_AfterUploadTasks)))
        .child(scroll().flex_1().child(items))
}

#[derive(Clone)]
pub(crate) struct NshToolEntry {
    pub id: &'static str,
    pub label: &'static str,
    pub icon: &'static str,
    pub badge: Option<&'static str>,
    pub enabled: bool,
    pub action: std::rc::Rc<dyn Fn(AppStore)>,
}

fn tool_entry(
    id: &'static str,
    key: sharex_l10n::Key,
    icon: &'static str,
    enabled: bool,
    action: impl Fn(AppStore) + 'static,
) -> NshToolEntry {
    NshToolEntry {
        id,
        label: tr(key),
        icon,
        badge: None,
        enabled,
        action: std::rc::Rc::new(action),
    }
}

fn open_active_tool(tool: ActiveTool) -> impl Fn(AppStore) + 'static {
    move |store| store.open_tool(tool)
}

/// GPUI 5-category tool definitions (`menus.rs::tool_categories`), sorted per category.
pub(crate) fn tool_categories() -> Vec<(&'static str, Vec<NshToolEntry>)> {
    let mut categories: Vec<(&'static str, Vec<NshToolEntry>)> = vec![
        (tr(m::MainMenuBuilder_ToolCategoryScreen), {
            let mut entries = vec![
                tool_entry(
                    "MainMenuBuilder_ColorPicker",
                    m::MainMenuBuilder_ColorPicker,
                    i::PALETTE,
                    true,
                    open_active_tool(ActiveTool::ColorPicker),
                ),
                tool_entry(
                    "MainMenuBuilder_Ruler",
                    m::MainMenuBuilder_Ruler,
                    i::MEASURE,
                    true,
                    open_active_tool(ActiveTool::Ruler),
                ),
            ];
            if sharex_tools::mouse_highlighter::AVAILABLE {
                entries.push(tool_entry(
                    "MainMenuBuilder_MouseHighlighter",
                    m::MainMenuBuilder_MouseHighlighter,
                    i::MOUSE_HIGHLIGHTER,
                    true,
                    open_active_tool(ActiveTool::MouseHighlighter),
                ));
            }
            entries.push(tool_entry(
                "MainMenuBuilder_PinToScreenDialog",
                m::MainMenuBuilder_PinToScreenDialog,
                i::PIN,
                true,
                |s| crate::flow_quick_actions::open_pin_startup(s),
            ));
            entries.push(tool_entry(
                "MainMenuBuilder_ClassicRuler",
                m::MainMenuBuilder_ClassicRuler,
                i::RULER,
                true,
                open_active_tool(ActiveTool::Ruler),
            ));
            entries.push(tool_entry(
                "MainMenuBuilder_ScreenColorPicker",
                m::MainMenuBuilder_ScreenColorPicker,
                i::SCREEN_COLOR_PICKER,
                true,
                open_active_tool(ActiveTool::ScreenColorPicker),
            ));
            entries
        }),
        (tr(m::MainMenuBuilder_ToolCategoryImages), {
            let mut photo = tool_entry(
                "MainMenuBuilder_PhotoEditor",
                m::MainMenuBuilder_PhotoEditor,
                i::LAYERS,
                true,
                |s| s.open_photo_editor(),
            );
            photo.badge = Some(tr(m::MainMenuBuilder_NewBadge));
            vec![
                tool_entry(
                    "MainMenuBuilder_BackgroundRemover",
                    m::MainMenuBuilder_BackgroundRemover,
                    i::BACKGROUND_REMOVER,
                    true,
                    open_active_tool(ActiveTool::BackgroundRemover),
                ),
                tool_entry(
                    "MainMenuBuilder_IconConverter",
                    m::MainMenuBuilder_IconConverter,
                    i::ICON_CONVERTER,
                    true,
                    open_active_tool(ActiveTool::IconConverter),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageBeautifier",
                    m::MainMenuBuilder_ImageBeautifier,
                    i::IMAGE_BEAUTIFIER,
                    true,
                    |s| s.open_editor_beautifier(None),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageCombiner",
                    m::MainMenuBuilder_ImageCombiner,
                    i::COMBINE,
                    true,
                    open_active_tool(ActiveTool::ImageCombiner),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageComparer",
                    m::MainMenuBuilder_ImageComparer,
                    i::IMAGE_COMPARER,
                    true,
                    open_active_tool(ActiveTool::ImageComparer),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageConverter",
                    m::MainMenuBuilder_ImageConverter,
                    i::IMAGE_CONVERTER,
                    true,
                    open_active_tool(ActiveTool::ImageConverter),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageEditor",
                    m::MainMenuBuilder_ImageEditor,
                    i::IMAGE_EDITOR,
                    true,
                    |s| s.open_editor_start_screen(),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageEffects",
                    m::MainMenuBuilder_ImageEffects,
                    i::MAGIC_WAND,
                    true,
                    open_active_tool(ActiveTool::ImageEffects),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageResizer",
                    m::MainMenuBuilder_ImageResizer,
                    i::RESIZE,
                    true,
                    open_active_tool(ActiveTool::ImageResizer),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageSplitter",
                    m::MainMenuBuilder_ImageSplitter,
                    i::SPLIT,
                    true,
                    open_active_tool(ActiveTool::ImageSplitter),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageThumbnailer",
                    m::MainMenuBuilder_ImageThumbnailer,
                    i::IMAGE_THUMBNAILER,
                    true,
                    open_active_tool(ActiveTool::ImageThumbnailer),
                ),
                photo,
                tool_entry(
                    "MainMenuBuilder_ImageViewer",
                    m::MainMenuBuilder_ImageViewer,
                    i::EYE,
                    true,
                    open_active_tool(ActiveTool::ImageViewer),
                ),
                tool_entry(
                    "MainMenuBuilder_ImageWatermark",
                    m::MainMenuBuilder_ImageWatermark,
                    i::STAMP,
                    true,
                    open_active_tool(ActiveTool::ImageWatermark),
                ),
            ]
        }),
        (tr(m::MainMenuBuilder_ToolCategoryVideo), {
            let mut video_editor = tool_entry(
                "MainMenuBuilder_VideoEditor",
                m::MainMenuBuilder_VideoEditor,
                i::FILM,
                true,
                open_active_tool(ActiveTool::VideoEditor),
            );
            video_editor.badge = Some(tr(m::MainMenuBuilder_NewBadge));
            let mut audio_editor = tool_entry(
                "MainMenuBuilder_AudioEditor",
                m::MainMenuBuilder_AudioEditor,
                i::AUDIO,
                true,
                open_active_tool(ActiveTool::AudioEditor),
            );
            audio_editor.badge = Some(tr(m::MainMenuBuilder_NewBadge));
            vec![
                tool_entry(
                    "MainMenuBuilder_AnimatedGifMaker",
                    m::MainMenuBuilder_AnimatedGifMaker,
                    i::ANIMATED_GIF_MAKER,
                    true,
                    open_active_tool(ActiveTool::AnimatedGifMaker),
                ),
                tool_entry(
                    "MainMenuBuilder_AnimatedGifTrimmer",
                    m::MainMenuBuilder_AnimatedGifTrimmer,
                    i::SCISSORS_FRAME,
                    true,
                    open_active_tool(ActiveTool::AnimatedGifTrimmer),
                ),
                audio_editor,
                tool_entry(
                    "MainMenuBuilder_VideoConverter",
                    m::MainMenuBuilder_VideoConverter,
                    i::VIDEO_CONVERTER,
                    true,
                    open_active_tool(ActiveTool::VideoConverter),
                ),
                video_editor,
                tool_entry(
                    "MainMenuBuilder_VideoPlayer",
                    m::MainMenuBuilder_VideoPlayer,
                    i::CIRCLE_PLAY,
                    true,
                    open_active_tool(ActiveTool::VideoPlayer),
                ),
                tool_entry(
                    "MainMenuBuilder_VideoThumbnailer",
                    m::MainMenuBuilder_VideoThumbnailer,
                    i::CLAPPERBOARD,
                    true,
                    open_active_tool(ActiveTool::VideoThumbnailer),
                ),
                tool_entry(
                    "MainMenuBuilder_VideoTrimmer",
                    m::MainMenuBuilder_VideoTrimmer,
                    i::SCISSORS,
                    true,
                    open_active_tool(ActiveTool::VideoTrimmer),
                ),
            ]
        }),
        (
            tr(m::MainMenuBuilder_ToolCategoryData),
            vec![
                tool_entry(
                    "MainMenuBuilder_AnalyzeImage",
                    m::MainMenuBuilder_AnalyzeImage,
                    i::ROBOT,
                    true,
                    open_active_tool(ActiveTool::AnalyzeImage),
                ),
                tool_entry(
                    "MainMenuBuilder_HashChecker",
                    m::MainMenuBuilder_HashChecker,
                    i::HASH,
                    true,
                    open_active_tool(ActiveTool::HashChecker),
                ),
                tool_entry(
                    "MainMenuBuilder_IndexFolder",
                    m::MainMenuBuilder_IndexFolder,
                    i::FOLDER_TREE,
                    true,
                    open_active_tool(ActiveTool::DirectoryIndexer),
                ),
                tool_entry(
                    "MainMenuBuilder_Metadata",
                    m::MainMenuBuilder_Metadata,
                    i::TAG,
                    true,
                    open_active_tool(ActiveTool::MetadataViewer),
                ),
                tool_entry(
                    "MainMenuBuilder_OCR",
                    m::MainMenuBuilder_OCR,
                    i::TEXT_RECOGNITION,
                    true,
                    open_active_tool(ActiveTool::Ocr),
                ),
                tool_entry(
                    "MainMenuBuilder_QRCode",
                    m::MainMenuBuilder_QRCode,
                    i::QR_CODE,
                    true,
                    open_active_tool(ActiveTool::QrCode),
                ),
                tool_entry(
                    "MainMenuBuilder_RemoteStorageBrowser",
                    m::MainMenuBuilder_RemoteStorageBrowser,
                    i::REMOTE_STORAGE_BROWSER,
                    true,
                    open_active_tool(ActiveTool::RemoteStorageBrowser),
                ),
            ],
        ),
        (tr(m::MainMenuBuilder_ToolCategorySystem), {
            let mut entries = Vec::new();
            if sharex_tools::borderless_window::available() {
                entries.push(tool_entry(
                    "MainMenuBuilder_BorderlessWindow",
                    m::MainMenuBuilder_BorderlessWindow,
                    i::BORDERLESS_WINDOW,
                    true,
                    open_active_tool(ActiveTool::BorderlessWindow),
                ));
            }
            entries.push(tool_entry(
                "MainMenuBuilder_ClipboardViewer",
                m::MainMenuBuilder_ClipboardViewer,
                i::CLIPBOARD_VIEWER,
                true,
                open_active_tool(ActiveTool::ClipboardViewer),
            ));
            entries.push(tool_entry(
                "MainMenuBuilder_InspectWindow",
                m::MainMenuBuilder_InspectWindow,
                i::INSPECT_WINDOW,
                true,
                open_active_tool(ActiveTool::InspectWindow),
            ));
            entries.push(tool_entry(
                "MainMenuBuilder_MonitorTest",
                m::MainMenuBuilder_MonitorTest,
                i::MONITOR_TEST,
                true,
                open_active_tool(ActiveTool::MonitorTest),
            ));
            entries.push(tool_entry(
                "MainMenuBuilder_NetworkMonitor",
                m::MainMenuBuilder_NetworkMonitor,
                i::ACTIVITY,
                true,
                open_active_tool(ActiveTool::NetworkMonitor),
            ));
            entries
        }),
    ];

    for (_, entries) in &mut categories {
        entries.sort_by_key(|e| e.label.to_lowercase());
    }
    categories
}

/// GPUI 5-category Tools grid (`menus.rs::tool_categories`), sorted per category and respecting `hidden_tools`.
fn tools_flyout(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let categories = tool_categories();

    let mut grid = view().gap_2();
    for (cat_index, (header, entries)) in categories.into_iter().enumerate() {
        let ids_in_cat: Vec<&'static str> = entries.iter().map(|e| e.id).collect();
        let cat_visible = move || {
            store.tools_editing.get() || ids_in_cat.iter().any(|id| store.is_tool_visible(id))
        };
        grid = grid.child(when(cat_visible, move || {
            let mut cells = view().flex_row().flex_wrap().gap_1();
            for entry in entries.iter().cloned() {
                let id = entry.id;
                cells = cells.child(when(
                    move || store.tools_editing.get() || store.is_tool_visible(id),
                    move || {
                        let action = entry.action.clone();
                        tool_grid_cell(
                            t,
                            entry.label,
                            entry.icon,
                            entry.badge.map(SharedString::from),
                            entry.enabled,
                            move || store.tools_editing.get(),
                            move || store.is_tool_visible(id),
                            move || {
                                if store.tools_editing.get_untracked() {
                                    store.toggle_tool_visibility(id);
                                } else {
                                    action(store);
                                }
                            },
                        )
                    },
                ));
            }
            let mut section = view().gap_1();
            if cat_index > 0 {
                section = section.child(nav_separator(t));
            }
            section
                .child(
                    text(header)
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || t.accent()),
                )
                .child(cells)
        }));
    }

    view()
        .flex_1()
        .gap_2()
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(t, tr(m::MainMenuBuilder_Tools)))
                .child(action_button(
                    t,
                    move || {
                        if store.tools_editing.get() {
                            tr(m::MainMenuBuilder_FinishEditingTools)
                        } else {
                            tr(m::MainMenuBuilder_EditTools)
                        }
                    },
                    ActionVariant::Ghost,
                    move || store.tools_editing.update(|v| *v = !*v),
                )),
        )
        .child(scroll().flex_1().child(grid))
}

/// `MainMenuBuilder.Debug`: debug log, display diagnostics, and the 5 test upload items.
fn debug_flyout(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let render_item = move |entry: crate::debug_menu::DebugMenuItem| match entry {
        crate::debug_menu::DebugMenuItem::ShowDebugLog => flyout_action(
            t,
            tr(m::MainMenuBuilder_ShowDebugLog),
            i::FILE_TEXT,
            None,
            true,
            move || crate::flow_diagnostics::open_debug_log_window(store),
        )
        .into_element(),
        crate::debug_menu::DebugMenuItem::ShareLogs => flyout_action(
            t,
            tr(m::MainMenuBuilder_ShareLogs),
            i::SHARE,
            None,
            true,
            move || crate::share_logs::open_share_logs_window(store),
        )
        .into_element(),
        crate::debug_menu::DebugMenuItem::DisplayDiagnostics => flyout_action(
            t,
            tr(m::MainMenuBuilder_DisplayDiagnostics),
            i::MONITOR,
            None,
            true,
            move || store.open_tool(ActiveTool::DisplayDiagnostics),
        )
        .into_element(),
        crate::debug_menu::DebugMenuItem::TestImageUpload => flyout_action(
            t,
            tr(m::MainMenuBuilder_TestImageUpload),
            i::IMAGE_UPLOAD,
            None,
            true,
            move || store.test_image_upload(false),
        )
        .into_element(),
        crate::debug_menu::DebugMenuItem::TestTextUpload => flyout_action(
            t,
            tr(m::MainMenuBuilder_TestTextUpload),
            i::FILE_UPLOAD,
            None,
            true,
            move || crate::debug_menu::run_test_text_upload(store),
        )
        .into_element(),
        crate::debug_menu::DebugMenuItem::TestFileUpload => flyout_action(
            t,
            tr(m::MainMenuBuilder_TestFileUpload),
            i::UPLOAD,
            None,
            true,
            move || store.test_image_upload(true),
        )
        .into_element(),
        crate::debug_menu::DebugMenuItem::TestUrlShortener => flyout_action(
            t,
            tr(m::MainMenuBuilder_TestUrlShortener),
            i::SHORT_LINK,
            None,
            true,
            move || crate::debug_menu::run_test_url_shortener(store),
        )
        .into_element(),
        crate::debug_menu::DebugMenuItem::TestUrlSharing => flyout_action(
            t,
            tr(m::MainMenuBuilder_TestUrlSharing),
            i::SHARE,
            None,
            true,
            move || crate::debug_menu::run_test_url_sharing(store),
        )
        .into_element(),
    };

    let mut items = view().gap_1();
    for entry in crate::debug_menu::debug_menu_items(false) {
        items = items.child(render_item(entry));
    }
    items = items.child(when(
        move || !store.uploads_disabled(),
        move || {
            let mut upload_items = view().gap_1();
            for entry in crate::debug_menu::debug_menu_items(true)
                .into_iter()
                .skip(2)
            {
                upload_items = upload_items.child(render_item(entry));
            }
            upload_items
        },
    ));
    items = items.child(nav_separator(t)).child(flyout_action(
        t,
        tr(m::AboutWindow_PreviewUpdateEffect),
        i::SPARKLES,
        None,
        true,
        move || store.trigger_restart_fx_preview(),
    ));
    view()
        .flex_1()
        .gap_1()
        .child(section_heading(t, tr(m::MainMenuBuilder_Debug)))
        .child(scroll().flex_1().child(items))
}

/// `MainMenuBuilder.BuildWorkflowsMenu`, as in the GPUI app's `menus.rs`: every hotkey with a job, named by its
/// description or job (`*` when it has its own settings), with its hotkey, then "Add workflows from Hotkey
/// settings...".
fn workflows_flyout(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let only_edited = store.workflows_only_edited.get_untracked();
    let mut items = view().gap_1();
    let mut any = false;
    for (index, hotkey) in store.hotkeys.get_untracked().into_iter().enumerate() {
        let task = &hotkey.task_settings;
        if task.job == HotkeyType::None || (only_edited && task.is_using_default_settings()) {
            continue;
        }
        any = true;
        let mut title = task.display_name();
        if !task.is_using_default_settings() {
            title.push('*');
        }
        let keys = hotkey
            .hotkey_info
            .is_valid()
            .then(|| hotkey.hotkey_info.display());
        items = items.child(workflow_item(t, title, keys, move || {
            store.run_workflow(index)
        }));
    }
    if any {
        items = items.child(nav_separator(t));
    }
    items = items.child(flyout_item(
        t,
        tr(m::MainMenuBuilder_AddWorkflowsFromHotkeySettings),
        i::KEYBOARD,
        None,
        move || store.open_view(MainView::HotkeySettings),
    ));
    view()
        .flex_1()
        .gap_1()
        .child(section_heading(t, tr(m::MainMenuBuilder_Workflows)))
        .child(scroll().flex_1().child(items))
}

/// One workflow: its name, and its hotkey on the right.
fn workflow_item(
    t: ShareXTheme,
    title: String,
    keys: Option<String>,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let row = view()
        .flex_row()
        .items_center()
        .gap_2()
        .child(
            view()
                .text_color(move || t.text_secondary())
                .child(sharex_nsh_ui::icon(i::WORKFLOWS, 14.0)),
        )
        .child(text(title).text_size(px(13.0)).text_color(move || t.text()));
    let mut item = nsh_base::button()
        .on_press(on_press)
        .w_full()
        .min_h(px(30.0))
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .px_3()
        .rounded(px(4.0))
        .active(|s| s.opacity(0.78))
        .child(row);
    if let Some(keys) = keys {
        item = item.child(
            text(keys)
                .text_size(px(11.0))
                .text_color(move || t.text_secondary()),
        );
    }
    item
}

fn destination_header_item(
    t: ShareXTheme,
    label: String,
    on_press: impl Fn() + 'static,
) -> impl IntoElement {
    let tooltip_label = label.clone();
    nsh_base::button()
        .on_press(on_press)
        .w_full()
        .min_w_0()
        .h(px(30.0))
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .rounded(px(4.0))
        .overflow_hidden()
        .bg(Hsla::transparent_black())
        .active(|s| s.opacity(0.78))
        .tooltip(sharex_nsh_ui::styled_tooltip(t, tooltip_label))
        .child(
            view()
                .flex_shrink_0()
                .text_color(move || t.text_secondary())
                .child(sharex_nsh_ui::icon(i::DESTINATIONS, 14.0)),
        )
        .child(
            view().flex_1().min_w_0().overflow_hidden().child(
                text(label)
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(move || t.text()),
            ),
        )
}

fn destination_check_item(
    t: ShareXTheme,
    label: String,
    checked: bool,
    on_toggle: impl Fn() + 'static,
) -> impl IntoElement {
    let tooltip_label = label.clone();
    nsh_base::button()
        .on_press(on_toggle)
        .w_full()
        .min_w_0()
        .h(px(30.0))
        .flex_row()
        .items_center()
        .gap_2()
        .px_3()
        .rounded(px(4.0))
        .overflow_hidden()
        .bg(move || {
            if checked {
                t.control_bg()
            } else {
                Hsla::transparent_black()
            }
        })
        .active(|s| s.opacity(0.8))
        .tooltip(sharex_nsh_ui::styled_tooltip(t, tooltip_label))
        .child(
            view()
                .flex_shrink_0()
                .size(px(15.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(move || {
                    if checked {
                        t.accent()
                    } else {
                        t.control_border()
                    }
                })
                .bg(move || {
                    if checked {
                        t.accent()
                    } else {
                        Hsla::transparent_black()
                    }
                })
                .items_center()
                .justify_center()
                .child(when(
                    move || checked,
                    move || {
                        view()
                            .text_color(move || t.accent_fg())
                            .child(sharex_nsh_ui::icon(i::CHECK, 10.0))
                    },
                )),
        )
        .child(
            view().flex_1().min_w_0().overflow_hidden().child(
                text(label)
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(move || t.text()),
            ),
        )
}

fn destinations_flyout(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .test_id("destinations-flyout")
        .w_full()
        .min_w_0()
        .flex_1()
        .gap_1()
        .child(section_heading(t, tr(m::MainMenuBuilder_Destinations)))
        .child(
            scroll().w_full().min_w_0().flex_1().child(
                view()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .child(dynamic(move || {
                        let mut sections = view().w_full().min_w_0().gap_1();
                        for section in menu_sections(store) {
                            let kind = section.kind;
                            sections = sections
                                .child(destination_header_item(t, section.header, move || {
                                    store.dest_section_open.update(|open| {
                                        *open = if *open == Some(kind) {
                                            None
                                        } else {
                                            Some(kind)
                                        };
                                    });
                                }))
                                .child(when(
                                    move || store.dest_section_open.get() == Some(kind),
                                    move || {
                                        let mut list = view().w_full().min_w_0().gap_1().pl_3();
                                        if section.items.is_empty() {
                                            return list.child(flyout_item(
                                                t,
                                                tr(m::DestinationWorkspace_AddDestination),
                                                i::DESTINATION_SETTINGS,
                                                None,
                                                move || {
                                                    store.open_view(MainView::DestinationSettings)
                                                },
                                            ));
                                        }
                                        for item in &section.items {
                                            let value = item.value.clone();
                                            let selected = item.selected;
                                            list = list.child(destination_check_item(
                                                t,
                                                item.label.clone(),
                                                selected,
                                                move || pick_menu_destination(store, kind, &value),
                                            ));
                                        }
                                        list
                                    },
                                ));
                        }
                        sections
                    }))
                    .child(nav_separator(t))
                    .child(flyout_item(
                        t,
                        tr(m::MainMenuBuilder_DestinationSettings),
                        i::DESTINATION_SETTINGS,
                        None,
                        move || store.open_view(MainView::DestinationSettings),
                    )),
            ),
        )
}

fn workspace(store: AppStore) -> impl IntoElement {
    view()
        .flex_1()
        .min_w_0()
        .min_h(px(0.0))
        .child(when(
            move || store.main_view.get() == MainView::About,
            move || crate::about_window::about_panel(store),
        ))
        .child(when(
            move || store.main_view.get() != MainView::About,
            move || {
                view()
                    .flex_1()
                    .min_w_0()
                    .min_h(px(0.0))
                    .p_5()
                    .gap_4()
                    .child(when(
                        move || store.main_view.get() == MainView::Tasks,
                        move || crate::main_tasks_view::tasks_workspace(store),
                    ))
                    .child(when(
                        move || store.main_view.get() == MainView::ApplicationSettings,
                        move || crate::settings_app::app_settings_view(store),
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
                        move || crate::tools_views::tools_workspace(store),
                    ))
                    .child(when(
                        move || store.main_view.get() == MainView::Stats,
                        move || {
                            let svcs = store.history_services();
                            sharex_nsh_history::stats_panel_with_services(
                                store.theme,
                                store.stats_items,
                                svcs.share_stats_snapshot,
                            )
                        },
                    ))
                    .child(when(
                        move || store.main_view.get() == MainView::Debug,
                        move || crate::settings_views::debug_view(store),
                    ))
                    .child(when(
                        move || store.main_view.get() == MainView::CustomUploaderSettings,
                        move || crate::uploaders_views::custom_uploader_settings_view(store),
                    ))
            },
        ))
}

/// The status bar is one row high whatever is put in it: a message's lines are joined into one.
fn single_line(message: &str) -> String {
    message
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn status_bar(store: AppStore) -> impl IntoElement {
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
        .gap_3()
        .child(
            view().flex_1().min_w_0().overflow_hidden().child(
                text(move || single_line(&store.status_line.get()))
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(move || t.text_secondary()),
            ),
        )
        .child(
            text(format!("v{} · NSH", env!("CARGO_PKG_VERSION")))
                .flex_shrink_0()
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
}

pub(crate) fn update_message_dialog(store: AppStore) -> impl IntoElement {
    app_window()
        .id("update-message-dialog")
        .kind(WindowKind::Dialog)
        .parent("main")
        .default_size(size(px(560.0), px(440.0)))
        .title(move || {
            let _ = store.theme.language.get();
            tr(sharex_l10n::helpers::UpdateMessageBox_UpdateMessageBox_update_is_available)
        })
        .open(move || store.update_dialog_open.get())
        .on_open_change(move |change| {
            if !change.open {
                store.update_dialog_open.set(false);
            }
        })
        .content(move || update_message_dialog_content(store))
}

pub(crate) fn update_message_dialog_content(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    dynamic(move || {
        let _ = t.language.get();
        let release = store.available_update.with(|c| c.borrow().clone());
        let staged_kind = store
            .staged_update
            .with(|c| c.borrow().as_ref().map(|s| s.action.clone()));
        let staging_error = match store.update_ui_state.get() {
            crate::store::UpdateUiState::AvailableNotifyOnly { staging_error, .. } => staging_error,
            _ => None,
        };
        let (current_line, latest_line, notes, notes_cut) = match release {
            Some(ref rel) => {
                let (cur, lat) = crate::updater_service::version_lines(
                    crate::updater_service::CURRENT_VERSION,
                    rel,
                );
                let (body, cut) = crate::updater_service::display_notes(&rel.body);
                (cur, lat, body, cut)
            }
            None => (String::new(), String::new(), String::new(), false),
        };
        let has_staged = staged_kind.is_some();
        let show_staging_retry = !has_staged && staging_error.is_some();
        let is_installer = matches!(
            staged_kind,
            Some(crate::updater_service::StagedAction::LaunchInstaller { .. })
        );
        let mut buttons = view().flex_row().justify_end().gap_2();
        if has_staged {
            buttons = buttons.child(action_button(
                t,
                if is_installer {
                    tr(m::UpdateMessageWindow_InstallUpdate)
                } else {
                    tr(m::AboutWindow_RestartToUpdate)
                },
                ActionVariant::Primary,
                move || store.install_and_restart_update(),
            ));
        } else if show_staging_retry {
            buttons = buttons.child(action_button(
                t,
                tr(sharex_l10n::ui::MessageBox_Retry),
                ActionVariant::Secondary,
                move || {
                    crate::updater_service::forget_rate_limit();
                    store.update_dialog_open.set(false);
                    store.check_updates_in_background();
                },
            ));
        }
        buttons = buttons
            .child(action_button(
                t,
                tr(m::UpdateMessageWindow_OpenReleasePage),
                if has_staged {
                    ActionVariant::Secondary
                } else {
                    ActionVariant::Primary
                },
                move || store.open_update_release_page(),
            ))
            .child(action_button(
                t,
                tr(sharex_l10n::helpers::OutputBoxWindow_Close),
                ActionVariant::Secondary,
                move || store.update_dialog_open.set(false),
            ));
        let mut root = view()
            .flex_1()
            .flex_col()
            .p_5()
            .gap_3()
            .bg(move || t.bg_main())
            .child(
                text(tr(sharex_l10n::helpers::UpdateMessageWindow_Header))
                    .text_size(px(18.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || t.text()),
            )
            .child(
                view()
                    .flex_col()
                    .gap_1()
                    .child(
                        text(current_line)
                            .text_size(px(12.0))
                            .text_color(move || t.text_secondary()),
                    )
                    .child(
                        text(latest_line)
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || t.text()),
                    ),
            );
        if let Some(reason) = staging_error.filter(|_| !has_staged) {
            let reason_line =
                tr(m::UpdateMessageWindow_AutoUpdateFailedReason).replace("{0}", &reason);
            root = root.child(
                view()
                    .flex_col()
                    .gap_1()
                    .p_3()
                    .rounded(px(6.0))
                    .bg(move || {
                        let mut c = t.status_error();
                        c.a = 0.10;
                        c
                    })
                    .border_1()
                    .border_color(move || {
                        let mut c = t.status_error();
                        c.a = 0.35;
                        c
                    })
                    .child(
                        text(tr(m::UpdateMessageWindow_AutoUpdateFailed))
                            .text_size(px(12.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(move || t.text()),
                    )
                    .child(
                        text(reason_line)
                            .text_size(px(12.0))
                            .text_color(move || t.status_error()),
                    ),
            );
        }
        root.child(
            nsh_core::element::scroll()
                .flex_1()
                .p_3()
                .rounded(px(6.0))
                .bg(move || t.bg_panel())
                .border_1()
                .border_color(move || t.border())
                .child(text(notes).text_size(px(12.0)).text_color(move || t.text())),
        )
        .child(when(
            move || notes_cut,
            move || {
                text(tr(m::UpdateMessageWindow_NotesCut))
                    .text_size(px(11.0))
                    .text_color(move || t.text_secondary())
            },
        ))
        .child(buttons)
    })
}

fn restart_fx_overlay(store: AppStore) -> impl IntoElement {
    crate::update_fx::restart_fx_overlay(store)
}

/// Close-guard confirmation shown when exiting ShareX while a screen recording is active.
pub(crate) fn recording_exit_confirm_dialog(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    when(
        move || store.recording_exit_confirm_open.get(),
        move || {
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .bg(hsla(0.0, 0.0, 0.0, 0.55))
                .child(
                    card(t)
                        .w(px(460.0))
                        .gap(px(12.0))
                        .child(
                            text("ShareX")
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || t.text()),
                        )
                        .child(
                            text(tr(m::ShareXCannotBeClosedWhileScreenRecordingIsActive))
                                .text_size(px(13.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(
                            view()
                                .flex_row()
                                .justify_end()
                                .gap(px(8.0))
                                .child(action_button(
                                    t,
                                    tr(m::TaskSettingsWindow_No),
                                    ActionVariant::Secondary,
                                    move || store.recording_exit_confirm_open.set(false),
                                ))
                                .child(action_button(
                                    t,
                                    tr(m::TaskSettingsWindow_Yes),
                                    ActionVariant::Primary,
                                    move || store.force_quit(),
                                )),
                        ),
                )
        },
    )
}

/// Confirmation modal for importing a `.sxcu` custom uploader file (`TaskHelpers.ImportCustomUploader`).
pub(crate) fn sxcu_import_dialog(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    when(
        move || store.sxcu_import_pending.with(|p| p.is_some()),
        move || {
            let pending = store.sxcu_import_pending.get_untracked();
            let Some(pending) = pending else {
                return view();
            };
            let has_destinations = pending.destinations.is_some();
            let prompt = match &pending.destinations {
                None => {
                    tr(m::TaskHelpers_AddCustomUploaderConfirmation).replace("{0}", &pending.label)
                }
                Some(d) => tr(m::TaskHelpers_SetActiveCustomUploaderConfirmation)
                    .replace("{0}", &pending.label)
                    .replace("{1}", d),
            };
            let mut buttons = view().flex_row().justify_end().gap(px(8.0));
            if has_destinations {
                buttons = buttons
                    .child(action_button(
                        t,
                        tr(m::MultiUploadConfirmationWindow_Cancel),
                        ActionVariant::Secondary,
                        move || store.sxcu_import_pending.set(None),
                    ))
                    .child(action_button(
                        t,
                        tr(m::TaskSettingsWindow_No),
                        ActionVariant::Secondary,
                        move || {
                            store.confirm_import_custom_uploader(false);
                        },
                    ))
                    .child(action_button(
                        t,
                        tr(m::TaskSettingsWindow_Yes),
                        ActionVariant::Primary,
                        move || {
                            store.confirm_import_custom_uploader(true);
                        },
                    ));
            } else {
                buttons = buttons
                    .child(action_button(
                        t,
                        tr(m::TaskSettingsWindow_No),
                        ActionVariant::Secondary,
                        move || store.sxcu_import_pending.set(None),
                    ))
                    .child(action_button(
                        t,
                        tr(m::TaskSettingsWindow_Yes),
                        ActionVariant::Primary,
                        move || {
                            store.confirm_import_custom_uploader(false);
                        },
                    ));
            }
            view()
                .absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .bg(hsla(0.0, 0.0, 0.0, 0.55))
                .child(
                    card(t)
                        .w(px(480.0))
                        .gap(px(12.0))
                        .child(
                            text(tr(m::TaskHelpers_CustomUploaderConfirmationTitle))
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(move || t.text()),
                        )
                        .child(
                            text(prompt)
                                .text_size(px(13.0))
                                .text_color(move || t.text_secondary()),
                        )
                        .child(buttons),
                )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_release() -> crate::updater_service::Release {
        crate::updater_service::Release {
            tag_name: "v0.7.0".to_owned(),
            html_url: String::new(),
            body: "Release notes for v0.7.0".to_owned(),
            prerelease: false,
            draft: false,
            published_at: String::new(),
        }
    }

    #[test]
    fn update_message_dialog_shows_staging_error_and_retry_only_when_failed() {
        #[component]
        fn FailedStagingDialogProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store
                .available_update
                .with(|c| *c.borrow_mut() = Some(sample_release()));
            store.update_dialog_open.set(true);
            store
                .update_ui_state
                .set(crate::store::UpdateUiState::AvailableNotifyOnly {
                    version: "v0.7.0".to_owned(),
                    staging_error: Some("manifest seq 9 is not newer than 9".to_owned()),
                });
            view()
                .w(px(560.0))
                .h(px(440.0))
                .child(update_message_dialog_content(store))
                .child(when(
                    move || !store.update_dialog_open.get(),
                    || text("dialog-closed-by-retry"),
                ))
        }

        #[component]
        fn NotifyOnlyDialogProbe() -> impl IntoElement {
            let store = AppStore::with_history(false);
            store
                .available_update
                .with(|c| *c.borrow_mut() = Some(sample_release()));
            store.update_dialog_open.set(true);
            store
                .update_ui_state
                .set(crate::store::UpdateUiState::AvailableNotifyOnly {
                    version: "v0.7.0".to_owned(),
                    staging_error: None,
                });
            view()
                .w(px(560.0))
                .h(px(440.0))
                .child(update_message_dialog_content(store))
        }

        crate::store_settings::set_headless_for_tests(true);

        let mut failed_cfg =
            nsh_engine::EngineConfig::new(nsh_engine::Root::of::<FailedStagingDialogProbe>());
        failed_cfg.viewport = size(px(560.0), px(440.0));
        let mut failed = nsh_testing::Headless::start(failed_cfg).unwrap();
        failed
            .wait_for(tr(m::UpdateMessageWindow_AutoUpdateFailed))
            .unwrap();
        failed
            .wait_for(
                &tr(m::UpdateMessageWindow_AutoUpdateFailedReason)
                    .replace("{0}", "manifest seq 9 is not newer than 9"),
            )
            .unwrap();
        failed
            .wait_for(tr(m::UpdateMessageWindow_OpenReleasePage))
            .unwrap();
        failed
            .wait_for(tr(sharex_l10n::helpers::OutputBoxWindow_Close))
            .unwrap();
        let retry_label = tr(sharex_l10n::ui::MessageBox_Retry);
        failed.wait_for(retry_label).unwrap();
        failed
            .press(&format!("role:button[{retry_label}]"))
            .unwrap();
        failed.wait_for("dialog-closed-by-retry").unwrap();

        let mut notify_cfg =
            nsh_engine::EngineConfig::new(nsh_engine::Root::of::<NotifyOnlyDialogProbe>());
        notify_cfg.viewport = size(px(560.0), px(440.0));
        let mut notify = nsh_testing::Headless::start(notify_cfg).unwrap();
        notify
            .wait_for(tr(m::UpdateMessageWindow_OpenReleasePage))
            .unwrap();
        notify
            .wait_for(tr(sharex_l10n::helpers::OutputBoxWindow_Close))
            .unwrap();
        assert!(!notify.shows(tr(m::UpdateMessageWindow_AutoUpdateFailed)));
        assert!(!notify.shows(retry_label));
    }
}

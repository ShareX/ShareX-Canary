//! ShareX-Canary Native Shell (NSH) application crate.
//!
//! Pure-Rust NSH root (`nsh.json` `"root": "App"`). Components run once; reactive bindings update
//! only the nodes whose signals changed.

mod about_window;
pub mod cli_dispatch;
mod capture_service;
mod sound_service;
mod update_fx;
mod watch_folders_service;
mod code_menu;
mod custom_uploader_settings;
pub mod csharp_takeover;
mod debug_menu;
mod desktop_integration;
mod flow_capture_upload;
mod flow_diagnostics;
mod flow_quick_actions;
mod flow_upload_dialogs;
mod main_recent_tasks;
mod main_start_screen;
mod main_task_menu;
mod main_tasks_view;
#[allow(dead_code)]
pub(crate) mod destination_fields;
#[allow(dead_code)]
pub(crate) mod destination_form;
#[allow(dead_code)]
pub(crate) mod destination_pages;
mod destination_accounts;
mod destination_catalog;
mod destination_ftp_view;
mod destination_import;
mod destination_providers;
mod destination_routes;
mod destination_s3_view;
mod destination_settings;
mod destinations_menu;
mod oauth_listener_window;
mod screen_recording;
#[cfg(test)]
#[allow(dead_code)]
pub(crate) mod test_support;
mod settings_app;
mod settings_backup;
mod settings_clipboard_formats;
mod settings_file_manager;
mod settings_hotkeys;
mod settings_integration;
mod settings_task;
mod settings_task_lists;
mod settings_task_pages;
mod settings_task_recorder;
mod settings_views;
mod shell;
mod store;
mod store_settings;
pub use store_settings::set_headless_for_tests;

/// Refusal message when uploads are disabled by `SystemOptions.DisableUpload` policy or user setting (policy wins).
pub fn disabled_upload_message_for(system_disabled: bool, setting_disabled: bool) -> Option<&'static str> {
    debug_menu::upload_refusal_message(system_disabled, setting_disabled)
}
mod tool_background_remover;
mod tool_clipboard_viewer;
mod tool_color_picker;
mod tool_hash_checker;
mod tool_image_batch;
mod tool_image_compose;
mod tool_image_effects;
mod tool_metadata_viewer;
mod tool_network_analyze;
mod tool_ocr;
mod tool_qr_code;
mod tool_remote_browser;
mod tool_screen_tools;
mod tool_system_tools;
mod tool_video_gif;
mod tool_video_tools;
mod tool_windows;
mod tools_extra;
mod tools_views;
mod updater_service;
mod uploaders_views;

use nsh_core::{element::desktop::window as app_window, prelude::*};

pub use debug_menu::{
    ConsoleLog, DebugForwardingLogger, configure_debug_log_file, guard_record, install_logger,
};
pub use log;

/// The app's UI set (`nsh.json` `"rust": "crates/sharex-nsh-app"`).
#[native_module("sharex/app")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

/// ShareX-Canary root component.
#[component]
pub fn App() -> impl IntoElement {
    let headless = cfg!(test) || crate::store_settings::headless();
    if !headless {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let startup = sharex_core::paths::AppPaths::detect_startup(&args);
        debug_menu::configure_debug_log_file(&startup.paths);
    }
    let state = store::AppStore::with_history(!headless);
    state.start_history();
    if !headless {
        settings_app::apply_saved(state.theme);
        flow_upload_dialogs::install_upload_prompts(state);
        desktop_integration::install(state);
        csharp_takeover::offer_once(state);
    }
    app_root(state)
}

/// Headless test helper mounting the full `App` with a silently staged A/B update ready to restart.
#[doc(hidden)]
#[component]
pub fn AppWithStagedUpdateForTests() -> impl IntoElement {
    let state = store::AppStore::with_history(false);
    let release = updater_service::Release {
        tag_name: "v0.5.0".to_owned(),
        html_url: updater_service::release_page_url("v0.5.0"),
        body: "Test release notes".to_owned(),
        prerelease: false,
        draft: false,
        published_at: String::new(),
    };
    let staged = updater_service::StagedUpdate {
        tag: "v0.5.0".to_owned(),
        action: updater_service::StagedAction::RestartToSlot,
        appimage: None,
        bundle: None,
    };
    state.available_update.with(|c| {
        *c.borrow_mut() = Some(release);
    });
    state.staged_update.with(|c| {
        *c.borrow_mut() = Some(staged);
    });
    state.update_ready_version.set(Some("v0.5.0".to_owned()));
    state
        .update_ui_state
        .set(store::UpdateUiState::ReadyToRestart {
            version: "v0.5.0".to_owned(),
            is_installer: false,
        });
    app_root(state)
}

fn app_root(state: store::AppStore) -> impl IntoElement {
    let content = move || {
        view()
            .flex_1()
            .bg(move || state.theme.bg_main())
            .text_color(move || state.theme.text())
            // A language change builds the shell again in the new language (navigation, headings, placeholders).
            .child(dynamic(move || {
                let _ = state.theme.language.get();
                shell::shell(state)
            }))
    };

    view()
        .flex_1()
        .child(
            app_window()
                .id("main")
                .title("ShareX Canary (NSH)")
                .content(content),
        )
        .child(shell::update_message_dialog(state))
        .child(shell::recording_exit_confirm_dialog(state))
        .child(csharp_takeover::takeover_dialog(state))
        .child(shell::sxcu_import_dialog(state))
        .child(main_start_screen::start_screen_window(state))
        .child(main_tasks_view::delete_confirm_dialog(state))
        .child(main_tasks_view::delete_remote_confirm_dialog(state))
        .child(flow_capture_upload::after_capture_window(state))
        .child(flow_capture_upload::before_upload_window(state))
        .child(flow_capture_upload::after_upload_window(state))
        .child(flow_capture_upload::file_exist_window(state))
        .child(flow_upload_dialogs::upload_confirmation_window(state))
        .child(flow_upload_dialogs::upload_dialogs_window(state))
        .child(flow_upload_dialogs::prompt_box_window(state))
        .child(flow_upload_dialogs::drag_drop_upload_window(state))
        .child(flow_diagnostics::response_window(state))
        .child(flow_diagnostics::error_window(state))
        .child(flow_diagnostics::toast_notification_window(state))
        .child(flow_diagnostics::debug_log_window(state))
        .child(flow_quick_actions::quick_task_menu_window(state))
        .child(flow_quick_actions::quick_task_menu_editor_window(state))
        .child(flow_quick_actions::actions_toolbar_window(state))
        .child(flow_quick_actions::actions_toolbar_editor_window(state))
        .child(flow_quick_actions::pin_startup_window(state))
        .child(flow_quick_actions::pin_to_screen_window(state))
        .child(flow_quick_actions::pin_to_screen_options_window(state))
        .child(flow_quick_actions::print_options_window(state))
        .child(flow_quick_actions::migration_report_window(state))
        .child(flow_quick_actions::icon_pack_prompt_window(state))
        .child(tool_windows::all_tool_windows(state))
        .child(screen_recording::screen_recorder_bar_window(state))
        .child(screen_recording::screen_record_window(state))
        .child(sharex_nsh_region::region_overlay_window_with_options(
            state.theme,
            state.region_open,
            state.region_backdrop,
            state.region_options,
            move |sel| state.record_region_capture(sel),
            move || {
                state.region_select_callback.with(|c| {
                    c.borrow_mut().take();
                });
                state.region_open.set(false);
                state.pending_screenshot.replace(None);
            },
        ))
        .child(sharex_nsh_editor::editor_window(
            state.theme,
            state.editor_open,
            state.editor_session,
            state.editor_rendered,
            state.editor_tool,
            move |img| state.save_edited_image(img),
            move || state.editor_open.set(false),
        ))
        .child(sharex_nsh_photo_editor::photo_editor_window(
            state.theme,
            state.photo_open,
            state.photo_session,
            state.photo_rendered,
            state.photo_layers,
            move |img| state.save_edited_image(img),
            move || state.photo_open.set(false),
        ))
}

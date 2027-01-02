//! ShareX-Canary Native Shell (NSH) application crate.
//!
//! Pure-Rust NSH root (`nsh.json` `"root": "App"`). Components run once; reactive bindings update
//! only the nodes whose signals changed.

mod about_details;
mod about_window;
mod components;
mod audio_editor;
pub mod cli_dispatch;
mod capture_service;
mod capture_thumbnail;
mod sound_service;
mod update_fx;
mod watch_folders_service;
mod code_menu;
mod custom_uploader_settings;
pub mod csharp_takeover;
mod debug_menu;
mod desktop_integration;
mod file_dialog_compat;
mod flow_capture_upload;
mod flow_diagnostics;
mod flow_quick_actions;
mod flow_upload_dialogs;
mod main_recent_tasks;
mod notification;
mod omasnap;
mod main_start_screen;
mod main_task_menu;
mod main_tasks_view;
mod pointer_log;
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
pub mod share_logs;
mod shell;
mod store;
mod store_settings;
pub use store_settings::{proxy_settings, set_headless_for_tests};
mod tool_background_remover;
mod tool_clipboard_viewer;
mod tool_color_picker;
mod tool_hash_checker;
mod tool_image_batch;
mod tool_image_compose;
mod image_effects_browser;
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
mod video_editor;

use nsh_core::{
    desktop::{WindowPlacement, WindowPosition},
    element::desktop::{current_window, window as app_window},
    geometry::{bounds, point, px, size},
    prelude::*,
};

pub use debug_menu::{
    ConsoleLog, DebugForwardingLogger, configure_debug_log_file, guard_record, install_logger,
};
pub use log;

/// Full desktop capabilities for ShareX-Canary, including click-through overlay windows
/// (`WindowKind::Overlay` / `WindowPointerEvents::BoxNone`) for the floating screen-recording bar.
pub fn app_capabilities() -> nsh_core::access::Capabilities {
    let mut caps = nsh_core::access::Capabilities::all();
    let mut windows = nsh_core::access::WindowsGrant::default();
    windows.overlay = true;
    caps.windows = Some(windows);
    caps
}

/// Root element for [`App`] with ShareX-Canary's desktop capabilities declared.
pub fn root() -> nsh_core::element::Root {
    nsh_core::element::Root::of::<App>().capabilities(app_capabilities())
}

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
        sharex_core::paths::set_sharex_special_folders(vec![(
            "ShareXImageEffects".to_owned(),
            startup.paths.image_effects_folder(),
        )]);
        about_window::set_portable(startup.paths.portable);
        debug_menu::configure_debug_log_file(&startup.paths);
        sharex_core::debug_log::write_line(sharex_core::diagnostics::START_MESSAGE);
        sharex_core::debug_log::write_line(&format!("Version: {}", env!("CARGO_PKG_VERSION")));
        updater_service::confirm_running_slot_healthy();
    }
    let state = store::AppStore::with_history(!headless);
    if !headless {
        nsh_core::element::desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
        apply_start(state, cli_dispatch::peek_silent());
        settings_app::apply_saved(state.theme);
        flow_upload_dialogs::install_upload_prompts(state);
        cli_dispatch::install(state);
        desktop_integration::install(state);
        state.install_auto_update_scheduler();
    } else {
        state.ensure_history_started();
    }
    app_root(state)
}

/// Starts with the main window and the start-up questions closed, or gets the window's history going.
fn apply_start(state: store::AppStore, silent: bool) {
    if state.starts_hidden(silent) {
        state.main_window_open.set(false);
        state.start_screen_open.set(false);
        state.quick.icon_pack_open.set(false);
    } else {
        state.ensure_history_started();
    }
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

/// Headless test helper asking the C# takeover question with every registration, its longest form.
#[doc(hidden)]
#[component]
pub fn TakeoverPromptForTests() -> impl IntoElement {
    let state = store::AppStore::with_history(false);
    state
        .csharp_takeover_modal
        .set(csharp_takeover::TakeoverModal::Ask(csharp_takeover::ALL.to_vec()));
    view().child(csharp_takeover::takeover_dialog(state))
}

/// Headless test helper mounting the full `App` on About after GitHub reported its rate limit.
#[doc(hidden)]
#[component]
pub fn AppWithRateLimitedUpdateCheckForTests() -> impl IntoElement {
    let state = store::AppStore::with_history(false);
    state.main_view.set(store::MainView::About);
    state.update_ui_state.set(store::UpdateUiState::RateLimited {
        until: chrono::DateTime::UNIX_EPOCH,
    });
    app_root(state)
}

fn app_root(state: store::AppStore) -> impl IntoElement {
    // A desktop with no tray must not leave a hidden ShareX with no way back.
    effect(move || state.reopen_without_tray());
    let content = move || {
        let window = current_window();
        state.set_main_window_ref(Some(window.clone()));
        // `RememberMainFormPosition` and `RememberMainFormSize`, read on each open (the
        // content is made again then) so reopening from the tray, or enabling a setting
        // mid-session, restores the last saved bounds instead of the startup placement.
        // `set_placement` takes the outer bounds that were saved, where `default_size`
        // would take a content size and grow the window by its title bar each restart;
        // it also fits the bounds back onto the displays there are now. The phase keeps
        // the bounds the window opened with from being noted (and then saved on a fast
        // close) before the restored bounds are reported: 0 restore pending, 1 restore
        // issued, 2 done.
        let phase = signal(if crate::store_settings::headless() { 2 } else { 0 });
        if phase.get_untracked() == 0 {
            let config = crate::store_settings::load_app_config();
            let window = window.clone();
            let phase = phase;
            effect(move || {
                let Some(window_state) = window.state() else {
                    return;
                };
                match phase.get_untracked() {
                    0 => {
                        let opened = window_state.placement.bounds;
                        let current = (
                            opened.origin.x.0.round() as i32,
                            opened.origin.y.0.round() as i32,
                            opened.size.width.0.round() as i32,
                            opened.size.height.0.round() as i32,
                        );
                        match store::main_window_restore_bounds(&config, current) {
                            Some((x, y, width, height)) => {
                                window.set_placement(WindowPlacement::new(
                                    window_state.placement.mode,
                                    bounds(
                                        point(px(x as f32), px(y as f32)),
                                        size(px(width as f32), px(height as f32)),
                                    ),
                                ));
                                phase.set(1);
                            }
                            None => phase.set(2),
                        }
                    }
                    1 => phase.set(2),
                    _ => {}
                }
            });
        }
        // The normal bounds, so closing can save them for the remember settings.
        effect(move || {
            if phase.get() != 2 {
                return;
            }
            if let Some(window_state) = window.state() {
                let bounds = window_state.placement.bounds;
                state.note_main_window_bounds((
                    bounds.origin.x.0.round() as i32,
                    bounds.origin.y.0.round() as i32,
                    bounds.size.width.0.round() as i32,
                    bounds.size.height.0.round() as i32,
                ));
            }
        });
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

    // Headless tests size the viewport themselves; a default size here would override it.
    let mut main_window = app_window().id("main");
    if !crate::store_settings::headless() {
        // Centered at the default size; the content restores the remembered placement
        // over this on each open.
        main_window = main_window
            .default_size(size(px(1280.0), px(820.0)))
            .default_position(WindowPosition::Center);
    }

    view()
        .flex_1()
        .child(
            main_window
                .title("ShareX Canary (NSH)")
                .open(move || state.main_window_open.get())
                .on_open_change(move |change| {
                    if !change.open {
                        state.main_window_closed();
                    }
                })
                .content(content),
        )
        .child(tool_windows::lazy_window(move || state.update_dialog_open.get(), move || shell::update_message_dialog(state)))
        .child(tool_windows::lazy_window(move || state.recording_exit_confirm_open.get(), move || shell::recording_exit_confirm_dialog(state)))
        .child(tool_windows::lazy_window(
            move || !matches!(state.csharp_takeover_modal.get(), csharp_takeover::TakeoverModal::Closed),
            move || csharp_takeover::takeover_dialog(state),
        ))
        .child(tool_windows::lazy_window(move || state.sxcu_import_pending.with(|p| p.is_some()), move || shell::sxcu_import_dialog(state)))
        .child(tool_windows::lazy_window(move || state.start_screen_open.get(), move || main_start_screen::start_screen_window(state)))
        .child(tool_windows::lazy_window(move || !state.pending_clear.with(Vec::is_empty), move || main_tasks_view::clear_view_dialog(state)))
        .child(tool_windows::lazy_window(move || main_tasks_view::delete_confirm_open(state, false), move || main_tasks_view::delete_confirm_dialog(state, false)))
        .child(tool_windows::lazy_window(move || main_tasks_view::delete_confirm_open(state, true), move || main_tasks_view::delete_confirm_dialog(state, true)))
        .child(tool_windows::lazy_window(move || state.delete_remote_confirm_open.get(), move || main_tasks_view::delete_remote_confirm_dialog(state)))
        .child(tool_windows::lazy_window(move || state.flow.after_capture_open.get(), move || flow_capture_upload::after_capture_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.before_upload_open.get(), move || flow_capture_upload::before_upload_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.after_upload_open.get(), move || flow_capture_upload::after_upload_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.file_exist_open.get(), move || flow_capture_upload::file_exist_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.confirm_open.get(), move || flow_upload_dialogs::upload_confirmation_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.dialog_open.get(), move || flow_upload_dialogs::upload_dialogs_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.prompt_open.get(), move || flow_upload_dialogs::prompt_box_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.drag_drop_open.get(), move || flow_upload_dialogs::drag_drop_upload_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.response_open.get(), move || flow_diagnostics::response_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.error_open.get(), move || flow_diagnostics::error_window(state)))
        .child(tool_windows::lazy_window(move || state.flow.toast_open.get(), move || notification::toast_notification_window(state)))
        .child(flow_diagnostics::debug_log_window(state))
        .child(tool_windows::lazy_window(move || state.quick.share_logs_open.get(), move || share_logs::share_logs_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.quick_menu_open.get(), move || flow_quick_actions::quick_task_menu_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.quick_editor_open.get(), move || flow_quick_actions::quick_task_menu_editor_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.toolbar_open.get(), move || flow_quick_actions::actions_toolbar_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.toolbar_editor_open.get(), move || flow_quick_actions::actions_toolbar_editor_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.pin_startup_open.get(), move || flow_quick_actions::pin_startup_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.pin_ids.with(|ids| !ids.is_empty()), move || flow_quick_actions::pin_to_screen_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.pin_options_open.get(), move || flow_quick_actions::pin_to_screen_options_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.print_open.get(), move || flow_quick_actions::print_options_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.migration_open.get(), move || flow_quick_actions::migration_report_window(state)))
        .child(tool_windows::lazy_window(move || state.quick.icon_pack_open.get(), move || flow_quick_actions::icon_pack_prompt_window(state)))
        .child(tool_windows::all_tool_windows(state))
        .child(screen_recording::screen_recorder_bar_window(state))
        .child(screen_recording::screen_record_window(state))
        .child(sharex_nsh_region::region_overlay_window_with_options(
            state.theme,
            state.region_open,
            state.region_backdrop,
            state.region_options,
            move |sel, drawn, shapes| state.record_region_capture(sel, drawn, shapes),
            move || state.cancel_region_selection(),
        ))
        .child(tool_windows::lazy_window(move || state.editor_open.get(), move || {
            sharex_nsh_editor::editor_window(
                state.theme,
                state.editor_open,
                state.editor_session,
                state.editor_rendered,
                state.editor_tool,
                move |img| state.save_edited_image(img),
                move || state.editor_open.set(false),
            )
        }))
        .child(tool_windows::lazy_window(move || state.photo_open.get(), move || {
            sharex_nsh_photo_editor::photo_editor_window(
                state.theme,
                state.photo_open,
                state.photo_session,
                state.photo_rendered,
                state.photo_layers,
                move |img| state.save_edited_image(img),
                move || state.photo_open.set(false),
            )
        }))
}

#[cfg(test)]
mod main_window_close_tests {
    use super::*;
    use nsh_core::desktop::TrayStatus;
    use sharex_l10n::{main as m, tr};

    fn probe(show_tray: bool, recording: bool) -> impl IntoElement {
        nsh_core::element::desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
        let store = store::AppStore::with_history(false);
        store.show_tray.set(show_tray);
        if recording {
            store.screen_record_window.update(|w| {
                w.open = true;
                w.status = screen_recording::ScreenRecordingStatus::Recording;
            });
        }
        app_root(store)
    }

    fn start(root: nsh_engine::Root) -> nsh_testing::Headless {
        store_settings::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(root);
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("ShareX Canary").unwrap();
        app
    }

    fn open(app: &mut nsh_testing::Headless, id: &str) -> bool {
        app.window_ids().unwrap().iter().any(|open| open == id)
    }

    #[component]
    fn TrayShown() -> impl IntoElement {
        probe(true, false)
    }

    #[component]
    fn TrayHidden() -> impl IntoElement {
        probe(false, false)
    }

    #[component]
    fn TrayShownRecording() -> impl IntoElement {
        probe(true, true)
    }

    #[component]
    fn TrayHiddenRecording() -> impl IntoElement {
        probe(false, true)
    }

    #[test]
    fn closing_the_main_window_keeps_running_behind_a_tray_icon() {
        for root in [nsh_engine::Root::of::<TrayShown>(), nsh_engine::Root::of::<TrayShownRecording>()] {
            let mut app = start(root);
            app.press_window_close("main").unwrap();
            assert!(!open(&mut app, "main"));
            assert!(!open(&mut app, "recording-exit-confirm"));
            assert!(!app.quit());
        }
    }

    #[test]
    fn closing_the_main_window_quits_without_a_tray_icon() {
        let mut app = start(nsh_engine::Root::of::<TrayHidden>());
        assert!(!app.quit());
        app.press_window_close("main").unwrap();
        assert!(app.quit());
    }

    #[component]
    fn TrayHiddenEditing() -> impl IntoElement {
        nsh_core::element::desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
        let store = store::AppStore::with_history(false);
        store.show_tray.set(false);
        store.open_editor_sample();
        app_root(store)
    }

    #[test]
    fn closing_the_main_window_keeps_an_open_editor() {
        const EDITOR: &str = "sharex-nsh-editor";
        let mut app = start(nsh_engine::Root::of::<TrayHiddenEditing>());
        app.press_window_close("main").unwrap();
        settle(&mut app);
        assert!(!app.quit());
        assert!(!open(&mut app, "main"));
        assert!(open(&mut app, EDITOR));
        // With no tray icon the main window comes back after the editor.
        app.press_window_close(EDITOR).unwrap();
        settle(&mut app);
        assert!(!open(&mut app, EDITOR));
        assert!(open(&mut app, "main"));
        close_main(&mut app, true);
    }

    #[test]
    fn closing_the_main_window_while_recording_asks_first_and_no_brings_it_back() {
        let mut app = start(nsh_engine::Root::of::<TrayHiddenRecording>());
        app.press_window_close("main").unwrap();
        assert!(!app.quit());
        assert!(open(&mut app, "recording-exit-confirm"));
        app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_No))).unwrap();
        assert!(!app.quit());
        assert!(open(&mut app, "main"));
        // Closing the question is the same as No.
        app.press_window_close("main").unwrap();
        app.press_window_close("recording-exit-confirm").unwrap();
        assert!(!app.quit());
        assert!(open(&mut app, "main"));
        app.press_window_close("main").unwrap();
        app.press(&format!("role:button[{}]", tr(m::TaskSettingsWindow_Yes))).unwrap();
        assert!(app.quit());
    }

    fn started(silent: bool) -> impl IntoElement {
        nsh_core::element::desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
        let store = store::AppStore::with_history(false);
        store.show_tray.set(true);
        apply_start(store, silent);
        app_root(store)
    }

    #[component]
    fn NormalStart() -> impl IntoElement {
        started(false)
    }

    #[component]
    fn SilentStart() -> impl IntoElement {
        started(true)
    }

    /// Starts ShareX with the tray status still unknown, as Linux does.
    fn start_tray(silent: bool) -> nsh_testing::Headless {
        store_settings::set_headless_for_tests(true);
        let root = if silent {
            nsh_engine::Root::of::<SilentStart>()
        } else {
            nsh_engine::Root::of::<NormalStart>()
        };
        let mut config = nsh_engine::EngineConfig::new(root);
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        if silent {
            settle(&mut app);
        } else {
            app.wait_for("ShareX Canary").unwrap();
        }
        assert_eq!(open(&mut app, "main"), !silent, "unknown changes nothing");
        app
    }

    /// Lets the app mount, or act on what just changed.
    fn settle(app: &mut nsh_testing::Headless) {
        app.wait(std::time::Duration::from_millis(100)).unwrap();
    }

    fn report(app: &mut nsh_testing::Headless, status: TrayStatus) {
        app.set_tray_status(status).unwrap();
        // A window the status opens comes from a task started by it.
        settle(app);
    }

    /// Closing the window keeps ShareX running only behind a usable tray.
    fn close_main(app: &mut nsh_testing::Headless, quits: bool) {
        app.press_window_close("main").unwrap();
        assert_eq!(app.quit(), quits);
    }

    #[test]
    fn with_no_tray_the_window_opens_and_closing_it_quits() {
        for silent in [false, true] {
            let mut app = start_tray(silent);
            report(&mut app, TrayStatus::Unavailable);
            assert!(open(&mut app, "main"), "silent {silent}");
            close_main(&mut app, true);
        }
    }

    #[test]
    fn with_a_tray_a_silent_start_stays_hidden_and_closing_keeps_running() {
        for silent in [false, true] {
            let mut app = start_tray(silent);
            report(&mut app, TrayStatus::Available);
            assert_eq!(open(&mut app, "main"), !silent);
            if !silent {
                close_main(&mut app, false);
            }
            assert!(!app.quit());
        }
    }

    #[test]
    fn a_tray_that_arrives_late_takes_over_without_closing_the_window() {
        for silent in [false, true] {
            let mut app = start_tray(silent);
            report(&mut app, TrayStatus::Unavailable);
            report(&mut app, TrayStatus::Available);
            assert!(open(&mut app, "main"), "silent {silent}");
            close_main(&mut app, false);
        }
    }

    #[test]
    fn a_tray_that_goes_away_brings_the_window_back_until_it_returns() {
        for silent in [false, true] {
            let mut app = start_tray(silent);
            report(&mut app, TrayStatus::Available);
            if !silent {
                app.press_window_close("main").unwrap();
            }
            assert!(!open(&mut app, "main"));
            report(&mut app, TrayStatus::Unavailable);
            assert!(open(&mut app, "main"), "silent {silent}");
            assert!(!app.quit());
            report(&mut app, TrayStatus::Available);
            assert!(open(&mut app, "main"));
            close_main(&mut app, false);
        }
    }

    #[test]
    fn a_window_closed_while_the_tray_is_unknown_comes_back_without_one() {
        let mut app = start_tray(false);
        close_main(&mut app, false);
        report(&mut app, TrayStatus::Unavailable);
        assert!(open(&mut app, "main"));
    }

    #[component]
    fn SilentStartSelectingARegion() -> impl IntoElement {
        nsh_core::element::desktop::set_quit_mode(nsh_core::desktop::QuitMode::Explicit);
        let store = store::AppStore::with_history(false);
        store.show_tray.set(true);
        apply_start(store, true);
        store.region_open.set(true);
        app_root(store)
    }

    #[test]
    fn the_window_waits_for_a_capture_to_end() {
        store_settings::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<SilentStartSelectingARegion>());
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        settle(&mut app);
        report(&mut app, TrayStatus::Unavailable);
        assert!(!open(&mut app, "main"));
        let overlay = app.window_ids().unwrap().pop().expect("the region overlay");
        app.press_window_close(&overlay).unwrap();
        settle(&mut app);
        assert!(open(&mut app, "main"));
    }

    #[component]
    fn ImportWithMainWindowClosed() -> impl IntoElement {
        let store = store::AppStore::with_history(false);
        store.main_window_open.set(false);
        store.sxcu_import_pending.set(Some(store::SxcuImportPending {
            path: "prompt.sxcu".into(),
            item: Default::default(),
            label: "Prompt".to_owned(),
            destinations: None,
        }));
        app_root(store)
    }

    /// Opening a `.sxcu` file can reach ShareX while its main window is closed.
    #[test]
    fn custom_uploader_prompt_shows_with_the_main_window_closed() {
        store_settings::set_headless_for_tests(true);
        let mut config = nsh_engine::EngineConfig::new(nsh_engine::Root::of::<ImportWithMainWindowClosed>());
        config.environment.os = nsh_core::platform::Os::Linux;
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(tr(m::TaskSettingsWindow_Yes)).unwrap();
        assert_eq!(app.window_ids().unwrap(), ["sxcu-import"]);
    }
}

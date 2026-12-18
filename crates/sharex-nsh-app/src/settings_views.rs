//! Real ShareX Settings, Hotkeys, Destinations, and Diagnostics views for Wave 4 (#2009).

use nsh_core::{element::Position, geometry::px, prelude::*};
use sharex_core::{AfterCaptureTasks, AfterUploadTasks};
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{ActionVariant, action_button, card, section_heading, setting_switch_row};

use crate::{
    capture_service,
    store::{AppStore, MainView},
};

const IMAGE_HOSTS: &[&str] = &["Imgur", "Dropbox", "Google Drive", "Amazon S3", "Custom Image Uploader"];
const TEXT_HOSTS: &[&str] = &["Pastebin", "GitHub Gist", "Hastebin", "Custom Text Uploader"];
const FILE_HOSTS: &[&str] = &["Dropbox", "Google Drive", "OneDrive", "Amazon S3", "FTP", "SFTP"];
const SHORTENERS: &[&str] = &["bit.ly", "TinyURL", "is.gd", "v.gd", "Custom URL Shortener"];

/// Task Settings view: After-capture & After-upload workflows + persistence.
pub(crate) fn task_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    scroll().flex_1().child(
        view()
            .gap_4()
            .child(section_heading(t, tr(m::MainMenuBuilder_TaskSettings)))
            .child(
                card(t)
                    .child(section_heading(t, tr(m::MainMenuBuilder_AfterCaptureTasks)))
                    .child(setting_switch_row(
                        t,
                        "Copy image to clipboard",
                        "Copy captured image directly to the system clipboard.",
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
                        "Write captured PNGs to the ShareX screenshots folder.",
                        move || {
                            store
                                .after_capture
                                .get()
                                .contains(AfterCaptureTasks::SaveImageToFile)
                        },
                        move |_| store.toggle_after_capture(AfterCaptureTasks::SaveImageToFile),
                    ))
                    .child(setting_switch_row(
                        t,
                        "Open in image editor",
                        "Launch ShareX Image Editor immediately after capture.",
                        move || {
                            store
                                .after_capture
                                .get()
                                .contains(AfterCaptureTasks::AnnotateImage)
                        },
                        move |_| store.toggle_after_capture(AfterCaptureTasks::AnnotateImage),
                    ))
                    .child(setting_switch_row(
                        t,
                        "Upload image to host",
                        "Upload captured image to the configured image destination.",
                        move || {
                            store
                                .after_capture
                                .get()
                                .contains(AfterCaptureTasks::UploadImageToHost)
                        },
                        move |_| store.toggle_after_capture(AfterCaptureTasks::UploadImageToHost),
                    )),
            )
            .child(
                card(t)
                    .child(section_heading(t, tr(m::MainMenuBuilder_AfterUploadTasks)))
                    .child(setting_switch_row(
                        t,
                        "Copy URL to clipboard",
                        "Copy the uploaded URL to the clipboard automatically.",
                        move || {
                            store
                                .after_upload
                                .get()
                                .contains(AfterUploadTasks::CopyURLToClipboard)
                        },
                        move |_| store.toggle_after_upload(AfterUploadTasks::CopyURLToClipboard),
                    ))
                    .child(setting_switch_row(
                        t,
                        "Shorten URL",
                        "Pass uploaded URLs through the configured URL shortener.",
                        move || {
                            store
                                .after_upload
                                .get()
                                .contains(AfterUploadTasks::UseURLShortener)
                        },
                        move |_| store.toggle_after_upload(AfterUploadTasks::UseURLShortener),
                    ))
                    .child(setting_switch_row(
                        t,
                        "Open URL",
                        "Open the uploaded URL in your default browser.",
                        move || store.after_upload.get().contains(AfterUploadTasks::OpenURL),
                        move |_| store.toggle_after_upload(AfterUploadTasks::OpenURL),
                    )),
            ),
    )
}

/// Hotkey Settings view backed by `sharex_core::settings::HotkeysConfig`.
pub(crate) fn hotkey_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    view()
        .flex_1()
        .gap_3()
        .child(section_heading(t, tr(m::MainMenuBuilder_HotkeySettings)))
        .child(
            card(t).flex_1().child(
                list(
                    move || store.hotkeys.with(Vec::len),
                    move |at: Position| {
                        let hk = computed(move || store.hotkeys.with(|v| v.get(at.index()).cloned()));
                        view()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .py_2()
                            .px_3()
                            .border_b_1()
                            .border_color(move || t.separator())
                            .child(
                                view()
                                    .gap_1()
                                    .child(
                                        text(move || {
                                            hk.get()
                                                .map(|h| {
                                                    if !h.task_settings.description.is_empty() {
                                                        h.task_settings.description
                                                    } else {
                                                        h.task_settings.job.name().to_owned()
                                                    }
                                                })
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(13.0))
                                        .text_color(move || t.text()),
                                    )
                                    .child(
                                        text(move || {
                                            hk.get()
                                                .map(|h| format!("{:?}", h.hotkey_info.hotkey))
                                                .unwrap_or_default()
                                        })
                                        .text_size(px(11.0))
                                        .text_color(move || t.text_secondary()),
                                    ),
                            )
                            .child(action_button(t, "Run", ActionVariant::Secondary, move || {
                                if let Some(h) = hk.get_untracked() {
                                    store.run_hotkey_job(h.task_settings.job);
                                }
                            }))
                    },
                )
                .keys(move || (0..store.hotkeys.with(Vec::len) as u64).collect::<Vec<u64>>())
                .estimated_item_size(px(46.0))
                .flex_1(),
            ),
        )
}

/// Destination Settings view editing real `TaskSettings` destination routes.
pub(crate) fn destination_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    scroll().flex_1().child(
        view()
            .gap_4()
            .child(section_heading(t, tr(m::MainMenuBuilder_DestinationSettings)))
            .child(dest_selector_card(
                t,
                "Image uploader",
                IMAGE_HOSTS,
                move || store.image_dest.get(),
                move |host| {
                    store.image_dest.set(host.to_owned());
                    store.persist_config();
                },
            ))
            .child(dest_selector_card(
                t,
                "Text uploader",
                TEXT_HOSTS,
                move || store.text_dest.get(),
                move |host| {
                    store.text_dest.set(host.to_owned());
                    store.persist_config();
                },
            ))
            .child(dest_selector_card(
                t,
                "File uploader",
                FILE_HOSTS,
                move || store.file_dest.get(),
                move |host| {
                    store.file_dest.set(host.to_owned());
                    store.persist_config();
                },
            ))
            .child(dest_selector_card(
                t,
                "URL shortener",
                SHORTENERS,
                move || store.shortener_dest.get(),
                move |host| {
                    store.shortener_dest.set(host.to_owned());
                    store.persist_config();
                },
            )),
    )
}

fn dest_selector_card(
    t: sharex_nsh_ui::ShareXTheme,
    title: &'static str,
    options: &'static [&'static str],
    current: impl Fn() -> String + Copy + 'static,
    on_pick: impl Fn(&'static str) + Copy + 'static,
) -> impl IntoElement {
    let mut row = view().flex_row().flex_wrap().gap_2();
    for &opt in options {
        row = row.child(action_button(
            t,
            opt,
            ActionVariant::Secondary,
            move || on_pick(opt),
        ));
    }
    card(t)
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .child(section_heading(t, title))
                .child(
                    text(move || format!("Active: {}", current()))
                        .text_size(px(12.0))
                        .text_color(move || t.accent()),
                ),
        )
        .child(row)
}

/// Live Debug & Diagnostics view for ShareX Canary (NSH).
pub(crate) fn debug_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let wayland = std::env::var("WAYLAND_DISPLAY").unwrap_or_else(|_| "(unset)".to_owned());
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_else(|_| "(unset)".to_owned());
    let screenshots = capture_service::screenshots_dir().display().to_string();
    let history_db = capture_service::history_db_path().display().to_string();

    card(t)
        .child(section_heading(t, "ShareX Canary (NSH) Diagnostics"))
        .child(text(format!("Version: v{} (Pure-Rust NSH, zero QuickJS)", env!("CARGO_PKG_VERSION"))).text_color(move || t.text()))
        .child(text(format!("Session: {desktop} · WAYLAND_DISPLAY={wayland}")).text_size(px(12.0)).text_color(move || t.text_secondary()))
        .child(text(format!("Screenshots: {screenshots}")).text_size(px(12.0)).text_color(move || t.text_secondary()))
        .child(text(format!("History DB: {history_db}")).text_size(px(12.0)).text_color(move || t.text_secondary()))
        .child(
            text(move || format!("Loaded history entries: {}", store.history_items.with(Vec::len)))
                .text_size(px(12.0))
                .text_color(move || t.text_secondary()),
        )
        .child(
            view()
                .flex_row()
                .gap_2()
                .child(action_button(t, "Back to Tasks", ActionVariant::Secondary, move || {
                    store.open_view(MainView::Tasks);
                }))
                .child(action_button(t, tr(m::AboutWindow_PreviewUpdateEffect), ActionVariant::Primary, move || {
                    store.trigger_restart_fx_preview();
                })),
        )
}

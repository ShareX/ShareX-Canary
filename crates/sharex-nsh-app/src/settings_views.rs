//! Real ShareX Settings, Hotkeys, Destinations, and Diagnostics views for Wave 4 (#2009).

use nsh_core::{geometry::px, prelude::*};
use sharex_core::{destinations_menu::destinations_menu_model};
use sharex_l10n::{main as m, tr};
use sharex_nsh_ui::{ActionVariant, action_button, card, section_heading};

use crate::{
    capture_service,
    store::{AppStore, MainView},
};

pub(crate) use crate::settings_task::task_settings_view;

pub(crate) use crate::settings_hotkeys::hotkey_settings_view;

/// Destination Settings view: the default task's destinations, from the same `sharex_core::destinations_menu`
/// model as the Destinations menu (display names, enum names stored).
pub(crate) fn destination_settings_view(store: AppStore) -> impl IntoElement {
    let t = store.theme;
    let model = destinations_menu_model(&store.destination_task_untracked());
    let mut page = view().gap_4().child(section_heading(t, tr(m::MainMenuBuilder_DestinationSettings)));
    for section in model.sections {
        let kind = section.kind;
        page = page.child(
            card(t)
                .child(section_heading(t, move || crate::shell::section_header(store, kind)))
                .child(crate::shell::destination_items(store, kind, section.items)),
        );
    }
    scroll().flex_1().child(page)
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
